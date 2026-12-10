import { and, desc, eq, inArray, isNull, or, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { z } from "zod";
import { areaReviewAction } from "../area-definitions.ts";
import { readAreas } from "../areas.ts";
import { visibleInboxAreas, visibleInboxItems } from "../db/inbox.ts";
import { requireRecordChange } from "../db/record-areas.ts";
import * as s from "../db/schema.ts";
import { conflict, forbidden, found } from "../errors.ts";
import {
  digestLineWaits,
  groupBursts,
  inboxCardKey,
  inboxCards,
  inboxRowRole,
} from "../inbox-cards.ts";
import { localizeInboxRow } from "../inbox-copy.ts";
import { languageOfActor } from "../language.ts";
import { meetingReference, meetingVisible } from "../meetings/visibility.ts";
import { agentCommentRule } from "../rules.ts";
import { assetUpdate } from "./assets.ts";
import { defineOp, idempotencyKey, type OpContext } from "./define.ts";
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
import { markDigestLineResolved, resolveDocSuggestion } from "./memory-core.ts";
import { approveWin, getWin, winUpdate } from "./portfolio-evidence.ts";
import {
  closePortfolioSuggestion,
  getAsset,
  portfolioChangePreview,
} from "./portfolio-fields.ts";
import { inboxRoleSql } from "./records.ts";
import { requestParticipant } from "./request-access.ts";

import {
  getRoutine,
  routineSuggestionInput,
  routineUpdate,
} from "./routines.ts";

const commentAdd = defineOp({
  name: "comment.add",
  summary: "Comment on a task; @handle signals that agent.",
  kind: "write",
  positional: ["id", "text"],
  input: z.strictObject({
    idempotencyKey: idempotencyKey.optional(),
    id: taskRef,
    text: z.string().trim().min(1).describe(agentCommentRule),
  }),
  async handler(ctx, { id, text }) {
    checkText(ctx, "comment", text);
    const task = await getTask(ctx, id);
    const created = await addComment(ctx, task, { body: text });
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
    const rows = await ctx.db
      .select({
        ...commentFields,
        fromMeeting: s.comment.fromMeeting,
        author: s.actor.handle,
        authorName: s.actor.name,
        authorRemovedAt: s.actor.removedAt,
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
    // A note accepted from a meeting is what people said: reference data.
    return rows.map(
      ({ fromMeeting, ...row }): typeof row & { reference?: string } =>
        fromMeeting ? { ...row, reference: meetingReference } : row,
    );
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
      ? "Apply a suggested task or page edit."
      : "Dismiss a suggested task or page edit.",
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
        await requireRecordChange(
          ctx.db,
          () => readAreas(ctx.db),
          "portfolio_suggestion",
          portfolio,
          portfolio,
        );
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
        const resolved = await resolveDocSuggestion(ctx, docSug, apply);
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
        const { base, title, body, side } = suggestion.patch ?? {};
        if (
          (base?.title !== undefined && task.title !== base.title) ||
          (base?.body !== undefined && task.body !== base.body) ||
          (side !== undefined &&
            (task.side !== base?.side || task.projectId !== base?.projectId))
        )
          conflict(
            "The suggested fields changed after this suggestion was filed.",
          );
        if (side !== undefined) {
          const [project] = task.projectId
            ? await ctx.db
                .select()
                .from(s.project)
                .where(eq(s.project.id, task.projectId))
            : [];
          if (project?.tier !== "produkt")
            conflict("Only product projects have a side.");
        }
        await ctx.audit.update("task", task, {
          title,
          body,
          side,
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
// These are the only kinds the installed desktop's InboxKind can deserialize.
export const defaultInboxKinds = [
  "assigned",
  "draft",
  "expiry",
  "answer",
  "approval",
  "suggestion",
  "mention",
] as const;

/** Options of inbox.list; push and Slack list the same way the web does. */
export type InboxListing = {
  cleared?: boolean;
  includeAllKinds?: boolean;
  limit?: number;
};

/**
 * The person's Inbox rows, each stamped with its card and that card's role
 * (inbox-cards.ts). inbox.list, the push badge and Slack's digest all read
 * this, so they count the same cards as the web pile.
 */
export async function listInbox(
  ctx: Pick<OpContext, "db" | "actor" | "now">,
  { cleared, includeAllKinds, limit }: InboxListing = {},
) {
  // Blocker: someone waits for this person. Record: an agent noted its
  // own work; nobody waits, it is listed after the blockers.
  const role = inboxRoleSql(s.inboxItem, s.task, creator, assignee);
  const assignmentOwner = alias(s.actor, "inbox_assignment_owner");
  const assignmentAgent = alias(s.actor, "inbox_assignment_agent");
  const sortFromKind = sql`coalesce(${portfolioAuthor.kind}, ${author.kind}, ${creator.kind}, ${ideaCommentAuthor.kind}, ${ideaCreator.kind})`;
  const delegated = sql`${s.inboxItem.meta}->>'assignmentOwnerId' is not null`;
  const rows = await ctx.db
    .select({
      id: s.inboxItem.id,
      kind: s.inboxItem.kind,
      reviewAreas: sql<boolean>`coalesce(${s.inboxItem.action} = ${areaReviewAction}, false)`,
      taskId: s.inboxItem.taskId,
      requestId: s.inboxItem.requestId,
      task: s.task.num,
      title: sql<
        string | null
      >`coalesce(${s.inboxItem.title}, ${s.task.title}, ${s.idea.title})`,
      stand: s.task.stand,
      timeWeekId: s.inboxItem.timeWeekId,
      timeEntryId: s.inboxItem.timeEntryId,
      projectId: s.inboxItem.projectId,
      meta: s.inboxItem.meta,
      week: s.timeWeek.week,
      weekNote: s.timeWeek.note,
      weekActor: weekPerson.handle,
      body: sql<string | null>`coalesce(${s.task.body}, ${s.idea.summary})`,
      status: s.task.status,
      blocker: s.task.blocker,
      from: sql<
        string | null
      >`case when ${delegated} then ${assignmentOwner.handle} else coalesce(${portfolioAuthor.handle}, ${author.handle}, ${creator.handle}, ${ideaCommentAuthor.handle}, ${ideaCreator.handle}) end`,
      fromKind: sql<
        "human" | "agent" | null
      >`case when ${delegated} then ${assignmentOwner.kind} else ${sortFromKind} end`,
      assignmentAgent: assignmentAgent.handle,
      project: s.project.slug,
      weight: s.task.weight,
      priority: s.task.priority,
      dueOn: s.task.dueOn,
      expiresAt: s.task.expiresAt,
      options: s.task.options,
      multiple: s.task.multiple,
      selections: s.task.selections,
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
      meetingId: s.inboxItem.meetingId,
      meetingState: s.meeting.state,
      // The open proposals: what the owner's card decides.
      meetingProposals: sql<number>`(select count(*)::int from ${s.meetingProposal} mp where mp."meeting_id" = ${s.meeting.id} and mp."state" = 'open')`,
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
      // Facts the card's role depends on (inbox-cards.ts); not listed.
      creatorKind: creator.kind,
      creatorOwnerId: creator.ownerId,
      assigneeOwnerId: assignee.ownerId,
      // Blocker: someone waits for this person. Record: an agent noted its
      // own work; nobody waits, it is listed apart and never counted.
      role,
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
    .leftJoin(
      assignmentOwner,
      sql`${assignmentOwner.id}::text = ${s.inboxItem.meta}->>'assignmentOwnerId'`,
    )
    .leftJoin(
      assignmentAgent,
      sql`${assignmentAgent.id}::text = ${s.inboxItem.meta}->>'assignmentAgentId'`,
    )
    .leftJoin(creator, eq(creator.id, s.task.creatorId))
    .leftJoin(assignee, eq(assignee.id, s.task.assigneeId))
    .leftJoin(s.project, eq(s.project.id, s.task.projectId))
    .leftJoin(s.comment, eq(s.comment.id, s.inboxItem.commentId))
    .leftJoin(author, eq(author.id, s.comment.authorId))
    .leftJoin(s.meeting, eq(s.meeting.id, s.inboxItem.meetingId))
    .leftJoin(s.idea, eq(s.idea.id, s.inboxItem.ideaId))
    .leftJoin(ideaCreator, eq(ideaCreator.id, s.idea.creatorId))
    .leftJoin(s.experiment, eq(s.experiment.id, s.inboxItem.experimentId))
    .leftJoin(s.ideaComment, eq(s.ideaComment.id, s.inboxItem.ideaCommentId))
    .leftJoin(
      ideaCommentAuthor,
      eq(ideaCommentAuthor.id, s.ideaComment.authorId),
    )
    .leftJoin(s.memoryDigest, eq(s.memoryDigest.id, s.inboxItem.memoryDigestId))
    .where(
      and(
        eq(s.inboxItem.actorId, ctx.actor.id),
        ctx.actor.role === "owner"
          ? undefined
          : sql`${s.inboxItem.action} is distinct from ${areaReviewAction}`,
        visibleInboxItems(true),
        visibleInboxAreas(await readAreas(ctx.db)),
        // A request card only while its viewer takes part in the request
        // (the audience request.list uses): a former reviewer sees nothing.
        or(
          isNull(s.inboxItem.requestId),
          sql`exists (select 1 from ${s.request} where ${s.request.id} = ${s.inboxItem.requestId} and ${requestParticipant(ctx)})`,
        ),
        // A card about a meeting this person may no longer see is gone.
        or(
          isNull(s.meeting.id),
          meetingVisible(ctx.actor.ownerId ?? ctx.actor.id),
        ),
        includeAllKinds
          ? undefined
          : inArray(s.inboxItem.kind, defaultInboxKinds),
        cleared ? undefined : isNull(s.inboxItem.clearedAt),
      ),
    )
    // What people put on this person's plate comes before agents' items.
    .orderBy(
      sql`${role} = 'record'`,
      sql`${sortFromKind} = 'agent' nulls first`,
      desc(s.inboxItem.createdAt),
    )
    .limit(limit ?? 100);
  const viewerLanguage = await languageOfActor(ctx.db, ctx.actor.id);
  const listed = rows.map(({ portfolioInput, portfolioBase, ...row }) => ({
    ...localizeInboxRow(row, viewerLanguage),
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
            viewerLanguage,
          )
        : null,
  }));
  const requestIds = [
    ...new Set(listed.flatMap((row) => (row.requestId ? [row.requestId] : []))),
  ];
  const requests = new Map(
    requestIds.length
      ? (
          await ctx.db
            .select()
            .from(s.request)
            .where(inArray(s.request.id, requestIds))
        ).map((row) => [row.id, row])
      : [],
  );
  const stamped = groupBursts(
    listed.map((row) => ({
      ...row,
      card: inboxCardKey(row),
      role: inboxRowRole(
        {
          ...row,
          record: row.role === "record",
          digestOpen: row.digestLines?.some(digestLineWaits),
        },
        row.requestId ? requests.get(row.requestId) : undefined,
        ctx.actor.id,
        ctx.now,
      ),
    })),
  );
  const roles = new Map(
    inboxCards(stamped).map((card) => [card.key, card.role]),
  );
  // Every row of a card shares the card's role; what waits comes first.
  return stamped
    .map(
      ({
        creatorKind: _kind,
        creatorOwnerId: _owner,
        assigneeOwnerId: _assignee,
        ...row
      }) => ({ ...row, role: roles.get(row.card) ?? row.role }),
    )
    .sort((a, b) => Number(a.role === "record") - Number(b.role === "record"));
}

const inboxList = defineOp({
  name: "inbox.list",
  summary: "List my unread inbox items.",
  kind: "read",
  input: z.strictObject({
    cleared: z.boolean().optional().describe("Include cleared items."),
    includeAllKinds: z
      .boolean()
      .optional()
      .describe("Include newer kinds (requests, time reviews, ideas, etc.)."),
    limit,
  }),
  handler: (ctx, input) => listInbox(ctx, input),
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
    await requireRecordChange(
      ctx.db,
      () => readAreas(ctx.db),
      "inbox_item",
      item,
      item,
    );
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
