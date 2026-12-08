import { and, desc, eq, isNull, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { z } from "zod";
import { visibleInboxItems } from "../db/inbox.ts";
import * as s from "../db/schema.ts";
import { conflict, forbidden, found } from "../errors.ts";
import { agentCommentRule } from "../rules.ts";
import { assetUpdate } from "./assets.ts";
import { defineOp } from "./define.ts";
import {
  actorRef,
  addComment,
  checkText,
  clearTaskInbox,
  getActor,
  getTask,
  human,
  limit,
  recordId,
  stamp,
  taskRef,
} from "./fields.ts";
import { approveWin, getWin, winUpdate } from "./portfolio-evidence.ts";
import {
  closePortfolioSuggestion,
  getAsset,
  portfolioChangePreview,
} from "./portfolio-fields.ts";

import {
  getRoutine,
  routineSuggestionInput,
  routineUpdate,
} from "./routines.ts";
import { markDigestLineResolved } from "./memory.ts";
import { syncDocLinks, touchProjectActivity } from "./memory-core.ts";

const commentAdd = defineOp({
  name: "comment.add",
  summary: "Comment on a task.",
  kind: "write",
  positional: ["id", "text"],
  input: z.strictObject({
    id: taskRef,
    text: z.string().trim().min(1).describe(agentCommentRule),
  }),
  async handler(ctx, { id, text }) {
    checkText(ctx, "comment", text);
    const task = await getTask(ctx, id);
    const created = await addComment(ctx, task, { body: text });
    await touchProjectActivity(ctx, task.projectId);
    return created;
  },
});
const commentList = defineOp({
  name: "comment.list",
  summary: "List task comments, optionally by author.",
  kind: "read",
  positional: ["id"],
  input: z.strictObject({ id: taskRef, author: actorRef.optional(), limit }),
  async handler(ctx, { id, author, limit }) {
    const task = await getTask(ctx, id);
    const person = author ? await getActor(ctx, author, false) : undefined;
    return ctx.db
      .select({
        ...commentFields,
        author: s.actor.handle,
        actorKind: s.actor.kind,
      })
      .from(s.comment)
      .innerJoin(s.actor, eq(s.actor.id, s.comment.authorId))
      .where(
        and(
          eq(s.comment.taskId, task.id),
          person ? eq(s.comment.authorId, person.id) : undefined,
        ),
      )
      .orderBy(desc(s.comment.createdAt))
      .limit(limit ?? 100);
  },
});
const commentFields = {
  id: s.comment.id,
  kind: s.comment.kind,
  body: s.comment.body,
  patch: s.comment.patch,
  createdAt: s.comment.createdAt,
  resolvedAt: s.comment.resolvedAt,
  resolvedBy: s.comment.resolvedBy,
};
function portfolioProposalInput(
  proposal: Pick<
    typeof s.portfolioSuggestion.$inferSelect,
    "op" | "input" | "base"
  >,
) {
  return proposal.op === "routine.update"
    ? routineSuggestionInput(
        proposal.input,
        Object.keys(proposal.base).filter(
          (key) => key !== "textBy" && key !== "scheduledBy",
        ),
      )
    : proposal.input;
}

function resolveSuggestion<N extends "suggestion.apply" | "suggestion.dismiss">(
  name: N,
  apply: boolean,
) {
  return defineOp({
    name,
    summary: apply
      ? "Apply a suggested task edit."
      : "Dismiss a suggested task edit.",
    kind: "write",
    positional: ["id"],
    input: z.strictObject({ id: recordId.describe("Suggestion ID.") }),
    async handler(ctx, { id }) {
      human(ctx);
      const [portfolio] = await ctx.db
        .select()
        .from(s.portfolioSuggestion)
        .where(eq(s.portfolioSuggestion.id, id));
      if (portfolio) {
        if (portfolio.recipientId !== ctx.actor.id)
          forbidden("This proposal belongs to another inbox.");
        if (portfolio.resolvedAt)
          conflict("This suggestion has already been resolved.");
        if (apply && portfolio.op === "win.add")
          await approveWin(ctx, portfolio);
        else if (apply) {
          const targetId = recordId.parse(portfolio.input.id);
          const operation =
            portfolio.op === "asset.update"
              ? assetUpdate
              : portfolio.op === "routine.update"
                ? routineUpdate
                : winUpdate;
          const row =
            portfolio.op === "asset.update"
              ? await getAsset(ctx, targetId)
              : portfolio.op === "routine.update"
                ? await getRoutine(ctx, targetId)
                : await getWin(ctx, targetId);
          const snapshot: s.Snapshot = row;
          if (
            Object.entries(portfolio.base).some(
              ([key, value]) =>
                JSON.stringify(snapshot[key]) !== JSON.stringify(value),
            )
          )
            conflict(
              "The suggested fields changed after this suggestion was filed.",
            );
          const input = portfolioProposalInput(portfolio);
          await operation.run({ ...ctx, proposed: true }, input);
        }
        return closePortfolioSuggestion(ctx, portfolio, apply);
      }
      const [docSug] = await ctx.db
        .select()
        .from(s.docSuggestion)
        .where(eq(s.docSuggestion.id, id));
      if (docSug) {
        if (docSug.resolvedAt)
          conflict("This suggestion has already been resolved.");
        const [doc] = await ctx.db
          .select()
          .from(s.doc)
          .where(eq(s.doc.id, docSug.docId));
        const targetDoc = found(doc, "Document");
        if (apply) {
          if (targetDoc.archivedAt)
            conflict("Restore the document before applying this suggestion.");
          if (
            (docSug.base.title !== undefined &&
              targetDoc.title !== docSug.base.title) ||
            (docSug.base.standMd !== undefined &&
              targetDoc.standMd !== docSug.base.standMd) ||
            (docSug.base.agentNotes !== undefined &&
              targetDoc.agentNotes !== docSug.base.agentNotes) ||
            (docSug.base.bodyMd !== undefined &&
              targetDoc.bodyMd !== docSug.base.bodyMd) ||
            (docSug.base.kind !== undefined &&
              targetDoc.kind !== docSug.base.kind)
          )
            conflict(
              "The suggested document fields changed after this suggestion was filed.",
            );
          const now = new Date(
            Math.max(ctx.now.getTime(), Date.parse(targetDoc.updatedAt) + 1),
          ).toISOString();
          const standChanged =
            docSug.standMd !== null && docSug.standMd !== targetDoc.standMd;
          const agentNotesChanged =
            docSug.agentNotes !== null &&
            docSug.agentNotes !== targetDoc.agentNotes;
          const updated = await ctx.audit.update("doc", targetDoc, {
            ...(docSug.title !== null ? { title: docSug.title } : {}),
            ...(docSug.standMd !== null ? { standMd: docSug.standMd } : {}),
            ...(docSug.agentNotes !== null
              ? { agentNotes: docSug.agentNotes }
              : {}),
            ...(docSug.bodyMd !== null ? { bodyMd: docSug.bodyMd } : {}),
            ...(docSug.kind !== null ? { kind: docSug.kind } : {}),
            ...(docSug.playbook !== null ? { playbook: docSug.playbook } : {}),
            ...(standChanged
              ? { standUpdatedAt: now, standUpdatedBy: ctx.actor.id }
              : {}),
            ...(agentNotesChanged
              ? { agentNotesUpdatedAt: now, agentNotesUpdatedBy: ctx.actor.id }
              : {}),
            verifiedAt: now,
            verifiedBy: ctx.actor.id,
            staleFlaggedAt: null,
            fadedAt: null,
            updatedBy: ctx.actor.id,
            updatedAt: now,
          });
          await ctx.audit.insert("doc_version", {
            docId: updated.id,
            title: updated.title,
            standMd: updated.standMd,
            agentNotes: updated.agentNotes,
            bodyMd: updated.bodyMd,
            actorId: ctx.actor.id,
            at: now,
          });
          await syncDocLinks(ctx, updated.id);
          await touchProjectActivity(ctx, updated.projectId);
        }
        const resolved = await ctx.audit.update("doc_suggestion", docSug, {
          resolvedAt: stamp(ctx),
          resolvedBy: ctx.actor.id,
          resolution: apply ? "applied" : "dismissed",
        });
        await markDigestLineResolved(
          ctx,
          "doc_suggestion",
          docSug.id,
          apply ? "applied" : "dismissed",
        );
        return resolved;
      }
      const [row] = await ctx.db
        .select()
        .from(s.comment)
        .where(and(eq(s.comment.id, id), eq(s.comment.kind, "suggestion")));
      const suggestion = found(row, "Suggestion");
      if (suggestion.resolvedAt)
        conflict("This suggestion has already been resolved.");
      const [task] = await ctx.db
        .select()
        .from(s.task)
        .where(eq(s.task.id, suggestion.taskId));
      if (apply) {
        if (task.status === "trash")
          conflict("Restore the task before applying this suggestion.");
        const { base, title, body } = suggestion.patch ?? {};
        if (
          (base?.title !== undefined && task.title !== base.title) ||
          (base?.body !== undefined && task.body !== base.body)
        )
          conflict(
            "The suggested fields changed after this suggestion was filed.",
          );
        await ctx.audit.update("task", task, {
          title,
          body,
          updatedAt: stamp(ctx),
        });
      }
      const result = await ctx.audit.update("comment", suggestion, {
        resolvedAt: stamp(ctx),
        resolvedBy: ctx.actor.id,
      });
      await clearTaskInbox(
        ctx,
        task,
        "suggestion",
        apply ? "applied" : "dismissed",
        { commentId: id },
      );
      return result;
    },
  });
}
const creator = alias(s.actor, "creator");
const author = alias(s.actor, "author");
const assignee = alias(s.actor, "assignee");
const weekPerson = alias(s.actor, "week_person");
const ideaCreator = alias(s.actor, "idea_creator");
const ideaCommentAuthor = alias(s.actor, "idea_comment_author");
const portfolioAuthor = alias(s.actor, "portfolio_author");
const inboxList = defineOp({
  name: "inbox.list",
  summary: "List my unread inbox items.",
  kind: "read",
  input: z.strictObject({
    cleared: z.boolean().optional().describe("Include cleared items."),
    limit,
  }),
  async handler(ctx, { cleared, limit }) {
    const rows = await ctx.db
      .select({
        id: s.inboxItem.id,
        kind: s.inboxItem.kind,
        taskId: s.inboxItem.taskId,
        task: s.task.num,
        title: sql<
          string | null
        >`coalesce(${s.inboxItem.title}, ${s.task.title}, ${s.idea.title})`,
        timeWeekId: s.inboxItem.timeWeekId,
        week: s.timeWeek.week,
        weekNote: s.timeWeek.note,
        weekActor: weekPerson.handle,
        body: sql<string | null>`coalesce(${s.task.body}, ${s.idea.summary})`,
        status: s.task.status,
        blocker: s.task.blocker,
        from: sql<
          string | null
        >`coalesce(${portfolioAuthor.handle}, ${author.handle}, ${creator.handle}, ${ideaCommentAuthor.handle}, ${ideaCreator.handle})`,
        fromKind: sql<
          "human" | "agent" | null
        >`coalesce(${portfolioAuthor.kind}, ${author.kind}, ${creator.kind}, ${ideaCommentAuthor.kind}, ${ideaCreator.kind})`,
        project: s.project.slug,
        weight: s.task.weight,
        priority: s.task.priority,
        dueOn: s.task.dueOn,
        expiresAt: s.task.expiresAt,
        options: s.task.options,
        answer: s.task.answer,
        assignee: assignee.handle,
        sourceId: sql<
          string | null
        >`coalesce(${s.task.sourceId}, ${s.idea.sourceId}, ${s.portfolioSuggestion.sourceId})`,
        commentId: s.inboxItem.commentId,
        portfolioSuggestionId: s.inboxItem.portfolioSuggestionId,
        portfolioTitle: s.portfolioSuggestion.title,
        portfolioInput: s.portfolioSuggestion.input,
        portfolioBase: s.portfolioSuggestion.base,
        portfolioEvidence: s.portfolioSuggestion.evidence,
        portfolioOp: s.portfolioSuggestion.op,
        comment: s.comment.body,
        patch: s.comment.patch,
        ideaId: s.inboxItem.ideaId,
        idea: s.idea.num,
        ideaStage: s.idea.stage,
        ideaQuote: s.idea.sourceQuote,
        revisitTrigger: s.idea.revisitTrigger,
        revisitOn: s.idea.revisitOn,
        experimentId: s.inboxItem.experimentId,
        experimentTitle: s.experiment.title,
        experimentHypothesis: s.experiment.hypothesis,
        experimentThreshold: s.experiment.threshold,
        experimentDueOn: s.experiment.dueOn,
        ideaCommentId: s.inboxItem.ideaCommentId,
        ideaComment: s.ideaComment.body,
        ideaPatch: s.ideaComment.patch,
        memoryDigestId: s.inboxItem.memoryDigestId,
        digestDay: s.memoryDigest.dayBerlin,
        digestLines: s.memoryDigest.lines,
        digestSummary: s.memoryDigest.summaryText,
        createdAt: s.inboxItem.createdAt,
        clearedAt: s.inboxItem.clearedAt,
        action: s.inboxItem.action,
      })
      .from(s.inboxItem)
      .leftJoin(s.timeWeek, eq(s.timeWeek.id, s.inboxItem.timeWeekId))
      .leftJoin(weekPerson, eq(weekPerson.id, s.timeWeek.actorId))
      .leftJoin(s.task, eq(s.task.id, s.inboxItem.taskId))
      .leftJoin(
        s.portfolioSuggestion,
        eq(s.portfolioSuggestion.id, s.inboxItem.portfolioSuggestionId),
      )
      .leftJoin(
        portfolioAuthor,
        eq(portfolioAuthor.id, s.portfolioSuggestion.authorId),
      )
      .leftJoin(creator, eq(creator.id, s.task.creatorId))
      .leftJoin(assignee, eq(assignee.id, s.task.assigneeId))
      .leftJoin(s.project, eq(s.project.id, s.task.projectId))
      .leftJoin(s.comment, eq(s.comment.id, s.inboxItem.commentId))
      .leftJoin(author, eq(author.id, s.comment.authorId))
      .leftJoin(s.idea, eq(s.idea.id, s.inboxItem.ideaId))
      .leftJoin(ideaCreator, eq(ideaCreator.id, s.idea.creatorId))
      .leftJoin(s.experiment, eq(s.experiment.id, s.inboxItem.experimentId))
      .leftJoin(s.ideaComment, eq(s.ideaComment.id, s.inboxItem.ideaCommentId))
      .leftJoin(
        ideaCommentAuthor,
        eq(ideaCommentAuthor.id, s.ideaComment.authorId),
      )
      .leftJoin(
        s.memoryDigest,
        eq(s.memoryDigest.id, s.inboxItem.memoryDigestId),
      )
      .where(
        and(
          eq(s.inboxItem.actorId, ctx.actor.id),
          visibleInboxItems(true),
          cleared ? undefined : isNull(s.inboxItem.clearedAt),
        ),
      )
      .orderBy(desc(s.inboxItem.createdAt))
      .limit(limit ?? 100);
    return rows.map(({ portfolioInput, portfolioBase, ...row }) => ({
      ...row,
      portfolioPreview:
        portfolioInput && portfolioBase && row.portfolioOp
          ? portfolioChangePreview(
              row.portfolioOp === "win.add"
                ? {
                    kind: portfolioInput.kind,
                    at: portfolioInput.at,
                    of: portfolioInput.of,
                  }
                : portfolioProposalInput({
                    op: row.portfolioOp,
                    input: portfolioInput,
                    base: portfolioBase,
                  }),
            )
          : null,
    }));
  },
});
const inboxClear = defineOp({
  name: "inbox.clear",
  summary: "Clear one of my inbox items.",
  kind: "write",
  positional: ["id"],
  input: z.strictObject({
    id: recordId.describe("Inbox item ID."),
    action: z
      .string()
      .max(80)
      .optional()
      .describe("Action recorded for this item."),
  }),
  async handler(ctx, { id, action }) {
    const [row] = await ctx.db
      .select()
      .from(s.inboxItem)
      .where(
        and(eq(s.inboxItem.id, id), eq(s.inboxItem.actorId, ctx.actor.id)),
      );
    const item = found(row, "Inbox item");
    if (item.kind === "expiry" && !item.clearedAt)
      conflict(
        "Use task.extend or task.status trash to answer an expiry notice.",
      );
    return item.clearedAt
      ? item
      : ctx.audit.update("inbox_item", item, {
          clearedAt: stamp(ctx),
          action: action ?? "cleared",
        });
  },
});

export const collaborationOps = [
  commentAdd,
  commentList,
  resolveSuggestion("suggestion.apply", true),
  resolveSuggestion("suggestion.dismiss", false),
  inboxList,
  inboxClear,
] as const;
