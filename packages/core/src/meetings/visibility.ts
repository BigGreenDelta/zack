import { and, eq, isNull, or, type SQL, sql } from "drizzle-orm";
import * as s from "../db/schema.ts";

/**
 * The one place that decides who sees a meeting: a one-to-one meeting is
 * restricted to its two participants, every other meeting to the workspace.
 * The `privat` branch's visibility rule replaces this function's body.
 */
export function meetingVisible(actorId: string): SQL {
  return or(
    eq(s.meeting.restricted, false),
    sql`${s.meeting.participants} @> ${JSON.stringify([{ actorId }])}::jsonb`,
  ) as SQL;
}

export function canSeeMeeting(
  actorId: string,
  meeting: Pick<typeof s.meeting.$inferSelect, "restricted" | "participants">,
) {
  return (
    !meeting.restricted ||
    meeting.participants.some((person) => person.actorId === actorId)
  );
}

/** Sources of restricted meetings the actor did not take part in. */
export function sourceVisible(actorId: string): SQL {
  return sql`not exists (select 1 from ${s.meeting} where ${and(
    eq(s.meeting.sourceId, s.source.id),
    eq(s.meeting.restricted, true),
    sql`not (${s.meeting.participants} @> ${JSON.stringify([{ actorId }])}::jsonb)`,
  )})`;
}

export const liveMeeting = isNull(sql`${s.meeting.meta}->>'deletedAt'`);
