import { and, eq, isNull, type SQL, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";

type Meeting = typeof s.meeting.$inferSelect;

/**
 * The one place that decides who sees a meeting and everything derived from
 * it (its source, proposals, cards, history and live events). The audience is
 * stored on the meeting as actor IDs; null means the whole workspace.
 *
 * - While Zack asks whether it may read the meeting: only the people who
 *   decide (its internal participants, else the owners).
 * - A restricted meeting: its internal participants and whoever shared it.
 * - Every other meeting: the workspace.
 */
export async function meetingAudience(
  db: Db,
  meeting: Pick<Meeting, "state" | "restricted" | "participants" | "meta">,
): Promise<string[] | null> {
  const people = deciders(meeting);
  if (meeting.state === "asking") {
    if (people.length) return people;
    const owners = await db
      .select({ id: s.actor.id })
      .from(s.actor)
      .where(and(eq(s.actor.role, "owner"), isNull(s.actor.disabledAt)));
    return owners.map((owner) => owner.id);
  }
  return meeting.restricted ? people : null;
}

/** The internal participants who use Zack, and whoever shared the notes. */
export function deciders(
  meeting: Pick<Meeting, "participants" | "meta">,
): string[] {
  const ids = new Set(
    meeting.participants.flatMap((person) =>
      person.actorId && !person.external ? [person.actorId] : [],
    ),
  );
  if (typeof meeting.meta.sharedBy === "string") ids.add(meeting.meta.sharedBy);
  return [...ids];
}

export function meetingVisible(actorId: string): SQL {
  return sql`(${s.meeting.audience} is null or ${s.meeting.audience} @> ${JSON.stringify([actorId])}::jsonb)`;
}

export function canSeeMeeting(
  actorId: string,
  meeting: Pick<Meeting, "audience">,
) {
  return !meeting.audience || meeting.audience.includes(actorId);
}

/** Sources that belong to a meeting the actor cannot see are hidden. */
export function sourceVisible(actorId: string): SQL {
  return sql`not exists (select 1 from ${s.meeting} where ${s.meeting.sourceId} = ${s.source.id} and not ${meetingVisible(actorId)})`;
}

/**
 * History events about a meeting the actor cannot see: the meeting itself,
 * and every record that names it (proposal, card, its source).
 */
export function meetingEventVisible(actorId: string): SQL {
  const snapshot = sql`coalesce(${s.event.after}, ${s.event.before})`;
  return sql`not exists (select 1 from ${s.meeting} where ${s.meeting.id}::text in (
    case when ${s.event.entity} = 'meeting' then ${s.event.entityId}::text end,
    ${snapshot}->>'meetingId',
    ${snapshot}->'meta'->>'meetingId'
  ) and not ${meetingVisible(actorId)})`;
}

/** The audience a history change about a meeting belongs to, for live events. */
export async function eventAudience(
  db: Db,
  entity: string,
  id: string,
  snapshot: Record<string, unknown> | null | undefined,
): Promise<string[] | null> {
  const meta = snapshot?.meta as Record<string, unknown> | undefined;
  const meetingId =
    entity === "meeting"
      ? id
      : typeof snapshot?.meetingId === "string"
        ? snapshot.meetingId
        : typeof meta?.meetingId === "string"
          ? meta.meetingId
          : undefined;
  if (!meetingId) return null;
  const [row] = await db
    .select({ audience: s.meeting.audience })
    .from(s.meeting)
    .where(eq(s.meeting.id, meetingId));
  return row?.audience ?? null;
}

export const liveMeeting = isNull(sql`${s.meeting.meta}->>'deletedAt'`);
