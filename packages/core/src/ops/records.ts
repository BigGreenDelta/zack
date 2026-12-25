import {
  type AnyColumn,
  and,
  eq,
  inArray,
  isNull,
  type SQL,
  sql,
} from "drizzle-orm";
import { readFor } from "../acl/recipients.ts";
import * as s from "../db/schema.ts";
import { waitingActions } from "../inbox-cards.ts";
import { sourceVisible } from "../meetings/visibility.ts";
import type { OpContext } from "./define.ts";

type Db = OpContext["db"];

/**
 * Blockers and records: the one place that decides whether a draft waits for
 * a person. A draft an agent wrote for its own work, or for another agent of
 * the same person, is a record ("Notiert"): people see what is being done
 * where, nobody waits for it, the agent may close it itself with proof, and
 * it expires when abandoned. Every other draft (a task for a person, for
 * another person's agent or the shared board, or extracted from a source)
 * asks a person for their time and is a blocker, with one exception in the
 * Inbox: a draft that one of the person's own agents made for that person,
 * not taken from a source, waits for nobody either (ownAgentDraftFor,
 * inbox-cards.ts), unless the person's autonomy is "approval".
 *
 * Creation and duplicate matching (arrival), assignment, undo and actor
 * removal (moveDraft), the sweep, the Inbox list, prime, push and its badge,
 * the chat agent's approval buttons, Slack's queue, DMs and digest all ask
 * these helpers; hand-over routing uses the same circle (samePerson).
 */
export const recordDays = 7;

export type Who = { id: string; kind: string; ownerId: string | null };
type Draftish = { status: string; sourceId: string | null };

export function isRecord(
  task: Draftish,
  creator: Who | null | undefined,
  assignee: Who | null | undefined,
  ownerStrict = false,
) {
  return (
    !ownerStrict &&
    task.status === "draft" &&
    !task.sourceId &&
    creator?.kind === "agent" &&
    assignee?.kind === "agent" &&
    (assignee.id === creator.id ||
      (!!creator.ownerId && assignee.ownerId === creator.ownerId))
  );
}

/** The person an actor works for: a person themselves, an agent its owner. */
export function personOf(actor: Pick<Who, "id" | "kind" | "ownerId">) {
  return actor.kind === "agent" ? actor.ownerId : actor.id;
}

/**
 * Both work for the same person. The circle rule: within it an agent's
 * confirmed task and a hand-over go through without the receiver accepting;
 * across it the receiver's person accepts first (a draft, or the hand-over's
 * review).
 */
export function samePerson(
  a: Pick<Who, "id" | "kind" | "ownerId">,
  b: Pick<Who, "id" | "kind" | "ownerId">,
) {
  const person = personOf(a);
  return !!person && person === personOf(b);
}

/**
 * Whose time an agent may commit on its person's word: its own, its person's,
 * or another agent's of the same person. Anyone else accepts a draft first.
 */
export function inOwnCircle(agent: Who, other: Who | null | undefined) {
  if (!other) return false;
  return other.id === agent.id || samePerson(agent, other);
}

/** The creator, assignee and owner autonomy of a task, as isRecord needs them. */
export async function taskParties(
  db: Db,
  task: { creatorId: string; assigneeId: string | null },
) {
  const ids = [task.creatorId, task.assigneeId].filter(
    (id): id is string => id !== null,
  );
  const rows = await db
    .select({
      id: s.actor.id,
      kind: s.actor.kind,
      ownerId: s.actor.ownerId,
      autonomyPreset: s.actor.autonomyPreset,
    })
    .from(s.actor)
    .where(inArray(s.actor.id, ids));
  const byId = (id: string | null) => rows.find((row) => row.id === id);
  const creator = byId(task.creatorId);
  const ownerId = creator?.ownerId ?? null;
  let ownerStrict = false;
  if (ownerId) {
    const owner =
      byId(ownerId) ??
      (
        await db
          .select({ autonomyPreset: s.actor.autonomyPreset })
          .from(s.actor)
          .where(sql`${s.actor.id} = ${ownerId}`)
      )[0];
    ownerStrict = owner?.autonomyPreset === "approval";
  }
  return { creator, assignee: byId(task.assigneeId), ownerStrict };
}

export async function taskIsRecord(
  db: Db,
  task: Draftish & { creatorId: string; assigneeId: string | null },
) {
  if (task.status !== "draft" || task.sourceId) return false;
  const { creator, assignee, ownerStrict } = await taskParties(db, task);
  return isRecord(task, creator, assignee, ownerStrict);
}

/**
 * Whether a draft is one of `personId`'s own agents' (inbox-cards.ts
 * ownAgentDraft): listed under Notiert for that person, never pushed or
 * counted, unless their autonomy asks to approve every task.
 */
export async function ownAgentDraftFor(
  db: Db,
  task: Draftish & { creatorId: string },
  personId: string,
) {
  if (task.status !== "draft" || task.sourceId) return false;
  const [creator] = await db
    .select({
      kind: s.actor.kind,
      ownerId: s.actor.ownerId,
      disabledAt: s.actor.disabledAt,
    })
    .from(s.actor)
    .where(eq(s.actor.id, task.creatorId));
  if (
    creator?.kind !== "agent" ||
    creator.ownerId !== personId ||
    creator.disabledAt
  )
    return false;
  const [person] = await db
    .select({ autonomyPreset: s.actor.autonomyPreset })
    .from(s.actor)
    .where(eq(s.actor.id, personId));
  return person?.autonomyPreset !== "approval";
}

/**
 * What one conversation has waiting for this person: its drafts, oldest
 * first, and its title unless they may not see the source. It is one card
 * (`groupBursts`), so push and Slack tell of it once.
 */
export function sourceDrafts(db: Db, sourceId: string, personId: string) {
  return readFor(db, personId, (db) => draftsOfSource(db, sourceId, personId));
}
async function draftsOfSource(db: Db, sourceId: string, personId: string) {
  const drafts = await db
    .select({ num: s.task.num, title: s.task.title })
    .from(s.inboxItem)
    .innerJoin(s.task, eq(s.task.id, s.inboxItem.taskId))
    .where(
      and(
        eq(s.inboxItem.actorId, personId),
        eq(s.inboxItem.kind, "draft"),
        isNull(s.inboxItem.clearedAt),
        eq(s.task.status, "draft"),
        eq(s.task.sourceId, sourceId),
      ),
    )
    .orderBy(s.task.num);
  const [source] = await db
    .select({ title: s.source.title })
    .from(s.source)
    .where(and(eq(s.source.id, sourceId), sourceVisible(personId)));
  return { title: source?.title, drafts };
}

type ActorColumns = { id: AnyColumn; kind: AnyColumn; ownerId: AnyColumn };

/** isRecord in SQL, for a task joined with its creator and assignee. */
export function recordSql(
  task: { status: AnyColumn; sourceId: AnyColumn },
  creator: ActorColumns,
  assignee: ActorColumns,
): SQL<boolean> {
  return sql<boolean>`coalesce(${task.status} = 'draft'
    and ${task.sourceId} is null
    and ${creator.kind} = 'agent'
    and ${assignee.kind} = 'agent'
    and (${assignee.id} = ${creator.id}
      or (${creator.ownerId} is not null and ${assignee.ownerId} = ${creator.ownerId}))
    and not exists (
      select 1 from ${s.actor} owner_actor
      where owner_actor.id = ${creator.ownerId}
        and owner_actor.autonomy_preset = 'approval'
    ), false)`;
}

/**
 * An Inbox item's role (the SQL twin of `inboxRowRole`, for what is decided
 * before a row is listed, such as Slack's instant notice and SQL ordering
 * before `inbox.list`'s limit). Known non-waiting kinds (notices, applied wiki
 * changes, ended keys, agent connections, time notices, area review, withdrawn
 * rows), the draft card of a record or of the person's own agent, and the "assigned" row of a task an agent
 * put on its own person's list (or another agent of that person's) are records.
 * A mention, question or approval on the same task still waits for a person.
 */
export function inboxRoleSql(
  item: {
    kind: AnyColumn;
    commentId: AnyColumn;
    action?: AnyColumn;
    actorId?: AnyColumn;
  },
  task: { status: AnyColumn; sourceId: AnyColumn; assignedBy: AnyColumn },
  creator: ActorColumns & { disabledAt: AnyColumn },
  assignee: ActorColumns,
): SQL<"blocker" | "record"> {
  // inbox-cards.ts ownAgentDraft: a draft of the person's own agent waits for nobody.
  const ownDraft = item.actorId
    ? sql`when ${item.kind} = 'draft' and ${task.sourceId} is null
      and ${creator.kind} = 'agent'
      and ${creator.ownerId} = ${item.actorId}
      and ${creator.disabledAt} is null
      and not exists (
        select 1 from ${s.actor} own_owner
        where own_owner.id = ${creator.ownerId}
          and own_owner.autonomy_preset = 'approval'
      ) then 'record'`
    : sql``;
  const actionRecord = item.action
    ? sql`when ${item.action} in ('withdrawn', 'review-areas') then 'record'
    when ${item.kind} in ('agent_connected', 'notice') and ${inArray(item.action, waitingActions)} then 'blocker'`
    : sql``;
  return sql<"blocker" | "record">`case
    ${actionRecord}
    when ${item.kind} in ('notice', 'agent_connected', 'key_ended', 'doc_change', 'time_rejected', 'time_runaway', 'time_budget', 'time_reminder') then 'record'
    when ${item.kind} = 'draft' and ${recordSql(task, creator, assignee)} then 'record'
    ${ownDraft}
    when ${item.kind} = 'assigned' and ${item.commentId} is null
      and ${creator.kind} = 'agent' and ${creator.ownerId} is not null
      and (${creator.ownerId} = ${assignee.id} or ${creator.ownerId} = ${assignee.ownerId})
      and not exists (
        select 1 from ${s.actor} colleague
        where colleague.id = ${task.assignedBy} and colleague.kind = 'human'
          and colleague.id <> ${creator.ownerId}
      ) then 'record'
    else 'blocker' end`;
}
