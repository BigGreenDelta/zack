import { and, eq, isNull, lt, sql } from "drizzle-orm";
import { isAreaOn } from "../areas.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import type { Audit, Entity } from "../events.ts";
import { type MeetingEnv, settleMeetings } from "./arrive.ts";
import { sendBriefings } from "./briefing.ts";
import { meetingSettings } from "./settings.ts";
import { syncGoogle } from "./sync-google.ts";

const googleEvery = 2 * 60_000;
const purgeEvery = 6 * 3_600_000;
let lastGoogle = 0;
let lastPurge = 0;
let running = false;

/** The meeting scheduler, run every minute by the server runtime. */
export async function meetingTick(env: MeetingEnv) {
  if (running) return;
  running = true;
  try {
    // Nothing runs before Google or Slack was connected once. After a
    // disconnect the rows stay, so retention keeps purging old transcripts.
    const [connected] = await env.db
      .select({ id: s.meetingConnection.id })
      .from(s.meetingConnection)
      .limit(1);
    if (!connected) return;
    const now = env.now.getTime();
    // With the Meetings area off, nothing arrives and no briefing goes out;
    // retention still purges old transcripts.
    if (await isAreaOn(env.db, "meetings")) {
      if (now - lastGoogle >= googleEvery) {
        lastGoogle = now;
        await syncGoogle(env);
      }
      await settleMeetings(env);
      await sendBriefings(env);
    }
    if (now - lastPurge >= purgeEvery) {
      lastPurge = now;
      await purgeTranscripts(env);
    }
  } finally {
    running = false;
  }
}

/**
 * Removes a source's text from the audit history, so retention and deletion
 * really remove the words. Event rows stay; their summaries stay readable.
 */
export async function scrubHistory(
  db: Db,
  entity: Entity,
  id: string,
  field: string,
  audit?: Audit,
) {
  audit?.redact(entity, id, field);
  const strip = (column: string) =>
    sql.raw(
      `case when jsonb_typeof(${column}) = 'object' then ${column} - '${field}' else ${column} end`,
    );
  await db.execute(sql`
    update ${s.event} set
      before = case when ${s.event.entityId} = ${id} then ${strip("before")} else before end,
      after = case when ${s.event.entityId} = ${id} then ${strip("after")} else after end,
      changes = (
        select coalesce(jsonb_agg(
          case when c->>'entity' = ${entity} and c->>'id' = ${id}
            then jsonb_build_object(
              'entity', c->'entity', 'id', c->'id',
              'before', case when jsonb_typeof(c->'before') = 'object' then (c->'before') - ${field} else c->'before' end,
              'after', case when jsonb_typeof(c->'after') = 'object' then (c->'after') - ${field} else c->'after' end)
            else c end), '[]'::jsonb)
        from jsonb_array_elements(${s.event.changes}) c)
    where ${s.event.changes} @> ${JSON.stringify([{ entity, id }])}::jsonb`);
}

/** Raw meeting text expires; summaries, tasks and timeline entries stay. */
export async function purgeTranscripts(env: Pick<MeetingEnv, "db" | "now">) {
  const { transcriptDays } = await meetingSettings(env.db);
  const cutoff = new Date(
    env.now.getTime() - transcriptDays * 86_400_000,
  ).toISOString();
  const expired = await env.db
    .select({ id: s.source.id, meta: s.source.meta })
    .from(s.source)
    .innerJoin(s.meeting, eq(s.meeting.sourceId, s.source.id))
    .where(
      and(
        lt(s.source.occurredAt, cutoff),
        isNull(sql`${s.source.meta}->>'textPurgedAt'`),
      ),
    );
  for (const source of expired) {
    await env.db
      .update(s.source)
      .set({
        text: "",
        meta: { ...source.meta, textPurgedAt: env.now.toISOString() },
      })
      .where(eq(s.source.id, source.id));
    await scrubHistory(env.db, "source", source.id, "text");
  }
  return expired.length;
}
