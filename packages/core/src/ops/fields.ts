import { t } from "@zack/i18n";
import {
  and,
  eq,
  inArray,
  isNull,
  like,
  type SQLWrapper,
  sql,
} from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { z } from "zod";
import { readFor } from "../acl/recipients.ts";
import {
  actorHandle,
  mentionFallbacks,
  mentionName,
  mentionPattern,
} from "../agent-handles.ts";
import * as s from "../db/schema.ts";
import { forbidden, found, OpError, validation } from "../errors.ts";
import { markdownText } from "../markdown-text.ts";
import { pageAddress } from "../page-addresses.ts";
import { getConfiguredPush, sendPush } from "../push.ts";
import { agentBodyRule } from "../rules.ts";
import { findTask, keyOf, taskName, taskReference } from "../task-keys.ts";
import { fieldLimits, type TextField, textLimit } from "../text-limits.ts";
import { aiIdentity } from "./ai-actor.ts";
import type { Actor, OpContext, RunContext } from "./define.ts";
import { ownAgentDraftFor, sourceDrafts, taskIsRecord } from "./records.ts";
import { rejectCredential } from "./request-text.ts";

export const taskRef = z
  .union([
    z.number().int().positive().max(2147483647),
    z.string().regex(taskReference),
  ])
  .describe("Task number, e.g. Z-12.");
export const ideaRef = z
  .union([
    z.number().int().positive().max(2147483647),
    z.string().regex(/^(?:I-)?\d{1,10}$/i),
  ])
  .describe("Idea number, e.g. I-12.");
export const slug = z
  .string()
  .regex(new RegExp(`^[a-z0-9][a-z0-9-]{0,${fieldLimits.slug - 1}}$`))
  .describe("Lowercase slug with hyphens.");
export const projectRef = slug.describe("Project slug.");
export const actorRef = slug.describe("Actor handle.");
export const recordId = z.uuid().describe("Record UUID.");
export const date = z.iso.date().describe("Calendar date (YYYY-MM-DD).");
export const datetime = z.iso
  .datetime({ offset: true })
  .describe("Timestamp with timezone (ISO 8601).");
export const title = z
  .string()
  .trim()
  .min(1)
  .describe(
    "Short, actionable title. Agents: at most 100 characters and no emoji.",
  );
export const body = z.string().describe(agentBodyRule);
export const limit = z
  .number()
  .int()
  .min(1)
  .max(500)
  .optional()
  .describe("Maximum items to return (default 100).");
export const offset = z
  .number()
  .int()
  .min(0)
  .max(2147483647)
  .optional()
  .describe("Skip this many matching records when paging (default 0).");
export const selectionList = z
  .array(z.string().trim().min(1).max(fieldLimits.answerOption))
  .min(1)
  .max(4);
export function selectedOptions(
  options: string[] | null,
  selections?: string[],
) {
  if (
    !options ||
    !selections?.length ||
    new Set(selections).size !== selections.length ||
    selections.some((choice) => !options.includes(choice))
  )
    validation("Choose one or more distinct listed options.");
  return options.filter((choice) => selections.includes(choice));
}
export const options = z
  .array(z.string().trim().min(1).max(fieldLimits.answerOption))
  .min(2)
  .max(4)
  .refine(
    (value) => new Set(value).size === value.length,
    "Answer options must be distinct.",
  )
  .describe("Two to four distinct choices.");

const textLimitLabels: Record<TextField, string> = {
  title: "Title",
  body: "Body",
  comment: "Comment",
  timelineTitle: "Timeline title",
  timelineBody: "Timeline body",
  status: "Status",
  doc: "Document",
  docTitle: "Document title",
  ideaTitle: "Idea title",
  ideaShort: "Idea summary",
  ideaNotes: "Idea notes",
  declineReason: "Reason",
  fact: "Fact",
};
export function checkText(
  ctx: OpContext,
  field: TextField,
  value: string | null | undefined,
  useAgentLimits = false,
) {
  if (value == null) return;
  const agent = useAgentLimits || ctx.actor.kind === "agent";
  const cap = textLimit(field, agent ? "agent" : "human");
  const length = Array.from(value).length;
  const title = field === "title" || field.endsWith("Title");
  const example = title
    ? 'Example: "Check the export".'
    : 'Example: "The test link is missing. Request it from the owner."';
  if (length > cap)
    validation(
      `${textLimitLabels[field]} is too long: ${length}/${cap} characters (limit ${cap}).`,
      example,
    );
  if (!agent) return;
  // Titles show in lists and notifications.
  if (title) {
    const emoji =
      value.match(/\p{Extended_Pictographic}|\p{Regional_Indicator}|\u20e3/gu)
        ?.length ?? 0;
    if (emoji)
      validation(
        `Remove emoji from the title: ${emoji} emoji symbols (limit 0).`,
        example,
      );
  }
  // Task, comment and timeline text is audited and shown to people. Wiki
  // pages are left out: they document setups such as "token=$ZACK_TOKEN".
  if (!field.startsWith("doc") && !field.startsWith("idea"))
    rejectCredential(value, field);
}

export function workspaceUrl(ctx: Pick<OpContext, "origin">, path: string) {
  const address = pageAddress(path);
  return ctx.origin ? new URL(address, ctx.origin).href : address;
}

export const stamp = (ctx: OpContext) => ctx.now.toISOString();
export const daysAfter = (date: Date, days: number) =>
  new Date(date.getTime() + days * 86_400_000);
export function today(ctx: OpContext, previous = false) {
  const format = new Intl.DateTimeFormat("en-CA", {
    timeZone: ctx.tz ?? process.env.ZACK_TZ ?? "Europe/Berlin",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  });
  const localDate = format.format(ctx.now);
  return previous
    ? daysAfter(new Date(localDate), -1).toISOString().slice(0, 10)
    : localDate;
}
/** The day new work goes on: its due day when that is still ahead, else today. */
export function workDay(ctx: OpContext, dueOn: string | null | undefined) {
  const day = today(ctx);
  return dueOn && dueOn > day ? dueOn : day;
}

/**
 * Task numbers named in text (`Z-12`, `z-12`, up to a task number's ten
 * digits): the one reading of task references in prose.
 */
export const taskNumsIn = (text: string) =>
  [...text.matchAll(/(?<![\p{L}\p{N}_-])z-(\d{1,10})(?!\d)/giu)]
    .map((match) => Number(match[1]))
    .filter((num) => num <= 2147483647);
export const ideaNo = (id: string | number) =>
  Number(String(id).replace(/^I-/i, ""));
export async function getTask(ctx: OpContext, id: string | number) {
  return found(await findTask(ctx.db, id), "Task");
}
export async function getIdea(ctx: OpContext, id: string | number) {
  const num = ideaNo(id);
  if (num < 1 || num > 2147483647)
    validation("Use a valid idea number, e.g. I-12.");
  const [row] = await ctx.db.select().from(s.idea).where(eq(s.idea.num, num));
  return found(row, "Idea");
}
export async function getProject(ctx: OpContext, slug: string) {
  const [row] = await ctx.db
    .select()
    .from(s.project)
    .where(eq(s.project.slug, slug));
  if (row) return row;
  // A wiki page's slug is no project: name the open ones to choose from.
  const open = await ctx.db
    .select({ slug: s.project.slug })
    .from(s.project)
    .where(isNull(s.project.archivedAt))
    .orderBy(s.project.sort, s.project.slug)
    .limit(10);
  throw new OpError(
    "not_found",
    open.length
      ? `Project not found. Open projects: ${open.map((p) => p.slug).join(", ")}.`
      : "Project not found. There are no open projects; leave project out.",
  );
}
// Historical authors still resolve, but only teammates can receive work.
const teammate = and(isNull(s.actor.disabledAt), sql`not ${aiIdentity}`);
export async function getActor(ctx: OpContext, handle: string, active = true) {
  const [row] = await ctx.db
    .select()
    .from(s.actor)
    .where(and(actorHandle(handle), active ? teammate : undefined));
  return found(row, "Actor");
}
export async function getDoc(ctx: OpContext, slug: string) {
  const [row] = await ctx.db.select().from(s.doc).where(eq(s.doc.slug, slug));
  return found(row, "Document");
}
export function human(ctx: OpContext) {
  if (ctx.actor.kind !== "human")
    forbidden("A human must perform this operation.");
}
export function owner(ctx: OpContext) {
  human(ctx);
  if (ctx.actor.role !== "owner")
    forbidden("Only the workspace owner can perform this operation.");
}
export function searchLike(column: SQLWrapper, query: string, prefix = false) {
  const escaped = query.toLowerCase().replace(/[\\%_]/g, "\\$&");
  return like(sql`lower(${column})`, `${prefix ? "" : "%"}${escaped}%`);
}

export type Task = typeof s.task.$inferSelect;
const pushTitles = {
  assigned: "push.assigned",
  draft: "push.draft",
  approval: "push.approval",
  suggestion: "push.suggestion",
  mention: "push.mention",
  blocker: "push.blocker",
  declined: "push.declined",
  unblocked: "push.unblocked",
  answered: "push.answered",
  answer: "serverPush.requestQuestionTitle",
  experiment_due: "push.experimentDue",
  idea_revisit: "push.ideaRevisit",
  idea_draft: "push.ideaDraft",
  idea_suggestion: "push.ideaSuggestion",
} as const;

export async function notify(
  ctx: RunContext,
  task: Task,
  kind:
    | Exclude<
        (typeof s.inboxKind.enumValues)[number],
        | "time_submitted"
        | "time_rejected"
        | "memory_digest"
        | "time_reminder"
        | "time_runaway"
        | "time_budget"
        | "notice"
        | "agent_connected"
        | "key_ended"
        | "doc_change"
        | "request"
        | "meeting"
      >
    | "declined"
    | "blocker"
    | "unblocked"
    | "answered",
  actorId: string | null,
  commentId?: string,
  {
    initiatorId = ctx.actor.id,
    forOwnerId,
    pairedAssignment = false,
  }: {
    initiatorId?: string;
    forOwnerId?: string;
    pairedAssignment?: boolean;
  } = {},
) {
  if (!actorId) return;
  const push = ctx.push ?? getConfiguredPush();
  if (
    push &&
    actorId !== (forOwnerId ?? initiatorId) &&
    kind !== "expiry" &&
    !pairedAssignment &&
    // A record is listed for its person but never pushed: nobody waits.
    !(
      kind === "draft" &&
      ((await taskIsRecord(ctx.db, task)) ||
        (await ownAgentDraftFor(ctx.db, task, actorId)))
    ) &&
    // One conversation is one card: its next draft joins the card they know.
    !(
      kind === "draft" &&
      task.sourceId &&
      (await sourceDrafts(ctx.db, task.sourceId, actorId)).drafts.length
    )
  ) {
    ctx.afterCommit.push(async (db) => {
      // A completion note can also name the creator. Keep the mention card
      // but send only the completion push, which already includes the note.
      if (
        kind === "mention" &&
        task.status === "done" &&
        actorId === task.creatorId &&
        ctx.audit.events.some((event) => event.op === "task.status")
      )
        return;
      if (kind === "draft" && task.sourceId) {
        const { title, drafts } = await sourceDrafts(
          db,
          task.sourceId,
          actorId,
        );
        // A preview (`doc.import` dryRun) left nothing to tell of.
        if (!drafts.length) return;
        if (drafts.length > 1)
          return sendPush(db, push, actorId, (language) => ({
            title: title ?? t(language, pushTitles.draft),
            body: [
              t(language, "webInbox.drafts", { count: drafts.length }),
              ...drafts.map((draft) => draft.title),
            ]
              .join(" · ")
              .slice(0, 300),
            // The card, not one of its tasks.
            path: "/inbox",
            tag: `zack-task-${task.num}`,
          }));
      }
      const ref = await readFor(db, actorId, (db) => keyOf(db, task));
      if (!ref) return;
      await sendPush(db, push, actorId, (language) => ({
        title: t(language, pushTitles[kind]),
        body: [
          `${ref} · ${task.title.slice(0, 200)}`,
          ...(kind === "answered" && task.answer
            ? [markdownText(task.answer).slice(0, 300)]
            : []),
          ...(kind === "blocker" && task.blocker
            ? [markdownText(task.blocker).slice(0, 300)]
            : []),
          ...(kind === "assigned" && task.stand
            ? [task.stand.next, task.stand.open]
            : []),
        ].join(" · "),
        path: `/inbox?t=${task.num}`,
        tag: `zack-task-${task.num}`,
      }));
    });
  }
  if (kind === "unblocked" || kind === "answered") return;
  return ctx.audit.insert("inbox_item", {
    actorId,
    kind:
      kind === "declined" ? "assigned" : kind === "blocker" ? "mention" : kind,
    taskId: task.id,
    commentId,
    meta: forOwnerId
      ? { assignmentOwnerId: forOwnerId, assignmentAgentId: ctx.actor.id }
      : undefined,
  });
}
/** Informational updates never create a waiting inbox card. */
export function pushTaskUpdate(
  ctx: RunContext,
  task: Pick<Task, "num" | "title">,
  actorId: string | null,
  update:
    | { kind: "done"; note?: string }
    | { kind: "unblocked"; reason: "done" | "removed"; blocker: number }
    | {
        kind: "comment";
        id: string;
        body: string;
        taskId: string;
        createdAt: string;
      },
) {
  if (!actorId || actorId === ctx.actor.id) return;
  const push = ctx.push ?? getConfiguredPush();
  if (!push) return;
  ctx.afterCommit.push(async (db) => {
    // addComment also records status notes, declines and run receipts. Only
    // a standalone comment has its own comment.add event after audit.flush.
    if (
      update.kind === "comment" &&
      !ctx.audit.events.some(
        (event) => event.op === "comment.add" && event.id === update.id,
      )
    )
      return;
    if (update.kind === "comment" && ctx.actor.kind === "agent") {
      // Only a reply to the participant whose last comment actually signalled
      // this agent. A second progress update has no such preceding signal.
      const reply = await db.query.agentSignal.findFirst({
        columns: { cursor: true },
        where: and(
          eq(s.agentSignal.agentId, ctx.actor.id),
          eq(s.agentSignal.taskId, update.taskId),
          eq(s.agentSignal.actorId, actorId),
          sql`${s.agentSignal.sourceEventId} = (
            select e.id from ${s.event} e where e.op = 'comment.add' and e.entity_id = (
              select c.id from ${s.comment} c where c.task_id = ${update.taskId}
                and c.created_at < ${update.createdAt} order by c.created_at desc limit 1
            )
          )`,
        ),
      });
      if (!reply) return;
    }
    const [ref, blockerKey] = await readFor(db, actorId, (db) =>
      keyOf(
        db,
        update.kind === "unblocked" ? [task, { num: update.blocker }] : [task],
      ),
    );
    if (!ref) return;
    await sendPush(db, push, actorId, (language) => {
      const label = `${ref} · ${task.title.slice(0, 200)}`;
      const by = `@${ctx.actor.handle}`;
      const path = `/inbox?t=${task.num}`;
      const tag = `zack-task-${task.num}`;
      if (update.kind === "unblocked") {
        const blocker = `${t(language, "webTasks.commentBlocker")} ${blockerKey}`;
        return {
          title: t(language, "push.unblocked"),
          body:
            update.reason === "done" && blockerKey
              ? `${label} — ${by} ${t(language, "webHistory.taskStatusDone", { ref: blocker })}`
              : label,
          path,
          tag,
        };
      }
      const source = update.kind === "comment" ? update.body : update.note;
      const excerpt = source && markdownText(source);
      return {
        title: `${by} ${t(language, update.kind === "comment" ? "webHistory.commentAdd" : "webHistory.taskStatusDone", { ref })}`,
        body: excerpt ? `${label} — ${excerpt.slice(0, 300)}` : label,
        path,
        tag,
      };
    });
  });
}

export async function clearTaskInbox(
  ctx: RunContext,
  task: Task,
  kind: (typeof s.inboxKind.enumValues)[number],
  action: string,
  { commentId, actorId }: { commentId?: string; actorId?: string } = {},
) {
  const items = await ctx.db
    .select()
    .from(s.inboxItem)
    .where(
      and(
        eq(s.inboxItem.taskId, task.id),
        eq(s.inboxItem.kind, kind),
        isNull(s.inboxItem.clearedAt),
        commentId ? eq(s.inboxItem.commentId, commentId) : undefined,
        actorId ? eq(s.inboxItem.actorId, actorId) : undefined,
      ),
    );
  for (const item of items)
    await ctx.audit.update("inbox_item", item, {
      clearedAt: stamp(ctx),
      action,
    });
}
/**
 * A task's blocker is gone, or a `newer` one replaced it: every card that
 * asked somebody to act on the old one is done. A plain mention stays.
 */
export async function clearBlockerCards(
  ctx: RunContext,
  taskId: string,
  action: string,
  newer?: string,
) {
  const items = await ctx.db
    .select({ item: s.inboxItem })
    .from(s.inboxItem)
    .innerJoin(s.comment, eq(s.comment.id, s.inboxItem.commentId))
    .where(
      and(
        eq(s.inboxItem.taskId, taskId),
        eq(s.inboxItem.kind, "mention"),
        eq(s.comment.kind, "blocker"),
        isNull(s.inboxItem.clearedAt),
        newer ? sql`${s.comment.id} <> ${newer}` : undefined,
      ),
    );
  for (const { item } of items)
    await ctx.audit.update("inbox_item", item, {
      clearedAt: stamp(ctx),
      action,
    });
}
/** The workspace owner: who decides when nobody else is left to. */
export async function workspaceOwner(ctx: RunContext) {
  const [owner] = await ctx.db
    .select()
    .from(s.actor)
    .where(
      and(
        eq(s.actor.role, "owner"),
        eq(s.actor.kind, "human"),
        isNull(s.actor.disabledAt),
        isNull(s.actor.removedAt),
      ),
    )
    .orderBy(s.actor.createdAt, s.actor.id)
    .limit(1);
  return owner;
}
/** The person an actor works for (or is), or the workspace owner when gone. */
export async function personFor(ctx: RunContext, who: Actor) {
  const [person] = await ctx.db
    .select()
    .from(s.actor)
    .where(eq(s.actor.id, who.ownerId ?? who.id));
  return person?.kind === "human" && !person.disabledAt
    ? person
    : workspaceOwner(ctx);
}
/**
 * The person who gave a task and hears how it goes: whoever assigned it, else
 * who made it (an agent stands for its person). Taking a task is not giving
 * it, so for work nobody else gave this is the person doing it. When the
 * giver is gone, the workspace owner. Never someone who may not see the task.
 */
export async function giver(ctx: RunContext, task: Task) {
  // Loaded lazily: request-access reaches back into this module.
  const { canSeeRequestTask } = await import("./request-access.ts");
  const person = alias(s.actor, "person");
  const rows = await ctx.db
    .select({ id: s.actor.id, person })
    .from(s.actor)
    .innerJoin(
      person,
      sql`${person.id} = case when ${s.actor.kind} = 'agent' then ${s.actor.ownerId} else ${s.actor.id} end`,
    )
    .where(
      inArray(
        s.actor.id,
        [task.assignedBy, task.creatorId, task.assigneeId].flatMap(
          (id) => id ?? [],
        ),
      ),
    );
  const personFor = (id: string | null) =>
    rows.filter((row) => row.id === id).map((row) => row.person);
  const gave = [
    ...(task.assignedBy === task.assigneeId ? [] : personFor(task.assignedBy)),
    ...personFor(task.creatorId),
  ].filter(({ id }) => id !== task.assigneeId);
  const last = await workspaceOwner(ctx);
  for (const who of [
    ...(gave.length ? gave : personFor(task.assigneeId)),
    ...(last ? [last] : []),
  ])
    if (
      !who.disabledAt &&
      !who.removedAt &&
      (await canSeeRequestTask({ ...ctx, actor: who }, task.id))
    )
      return who;
}
/** Who decides on a task: the person it is with, else the one who gave it. */
export async function reviewers(ctx: RunContext, task: Task) {
  if (task.assigneeId) {
    const [assignee] = await ctx.db
      .select()
      .from(s.actor)
      .where(eq(s.actor.id, task.assigneeId));
    if (assignee?.kind === "human" && !assignee.disabledAt) return assignee.id;
  }
  return (await giver(ctx, task))?.id ?? null;
}
/**
 * Who decides whether a task that ran out is still wanted. What an agent made
 * for itself nobody else gave: it stays the agent's, not one card each for
 * its person.
 */
export async function expiryDecider(ctx: RunContext, task: Task) {
  const own =
    task.assigneeId === task.creatorId &&
    (task.assignedBy ?? task.creatorId) === task.creatorId;
  const [maker] = own
    ? await ctx.db.select().from(s.actor).where(eq(s.actor.id, task.creatorId))
    : [];
  return maker?.kind === "agent" && !maker.disabledAt
    ? maker.id
    : reviewers(ctx, task);
}
/** Who can act on a blocker that names nobody; never whoever raised it. */
export async function blockerFor(
  ctx: RunContext,
  task: Task,
  authorId: string | null,
) {
  const holder = task.assigneeId
    ? await ctx.db.query.actor.findFirst({
        where: and(
          eq(s.actor.id, task.assigneeId),
          eq(s.actor.kind, "human"),
          isNull(s.actor.disabledAt),
        ),
      })
    : undefined;
  return [holder, await giver(ctx, task)].find(
    (person) => person && person.id !== authorId,
  );
}
/**
 * Whoever a comment names gets a card. A blocker that names no person goes to
 * the one who can act: the person whose task it stops, else whoever gave it.
 */
export async function addComment(
  ctx: RunContext,
  task: Task,
  values: Pick<typeof s.comment.$inferInsert, "body" | "kind" | "patch">,
  mentions?: { notified: string[]; unresolved: string[] },
) {
  const comment = await ctx.audit.insert("comment", {
    taskId: task.id,
    authorId: ctx.actor.id,
    ...values,
  });
  const readers = new Set(
    comment.kind === "comment" && task.status !== "trash"
      ? [task.assigneeId, task.creatorId]
      : [],
  );
  const handles = new Set(
    Array.from(values.body.matchAll(mentionPattern), (match) =>
      match[1].toLowerCase(),
    ),
  );
  const free = await mentionFallbacks(ctx.db, [...handles]);
  const mentioned = new Set<string>();
  let reachedPerson = false;
  for (const handle of handles) {
    const [recipient] = await ctx.db
      .select()
      .from(s.actor)
      .where(and(actorHandle(mentionName(handle, free)), teammate));
    if (!recipient) mentions?.unresolved.push(handle);
    else if (recipient.id !== ctx.actor.id && !mentioned.has(recipient.id)) {
      mentioned.add(recipient.id);
      // A mention signals an agent; one that cannot see the task cannot act on it.
      // Loaded lazily: request-access reaches back into this module.
      const { canSeeRequestTask } = await import("./request-access.ts");
      if (
        recipient.kind === "agent" &&
        !(await canSeeRequestTask({ ...ctx, actor: recipient }, task.id))
      )
        validation(
          `@${handle} cannot see ${await taskName(ctx.db, task)}, so a mention would not reach it. Ask it without the task: request.handoff with form question and target ${handle}.`,
        );
      readers.delete(recipient.id);
      reachedPerson ||= recipient.kind === "human";
      await notify(
        ctx,
        task,
        comment.kind === "blocker" ? "blocker" : "mention",
        recipient.id,
        comment.id,
      );
      mentions?.notified.push(recipient.handle);
    }
  }
  if (comment.kind === "blocker" && !reachedPerson) {
    const who = await blockerFor(ctx, task, ctx.actor.id);
    if (who) {
      await notify(ctx, task, "blocker", who.id, comment.id);
      mentions?.notified.push(who.handle);
    }
  }
  for (const id of readers)
    pushTaskUpdate(ctx, task, id, {
      kind: "comment",
      id: comment.id,
      taskId: task.id,
      createdAt: comment.createdAt,
      body: comment.body,
    });
  return comment;
}
