import { and, eq, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { aiIdentity } from "./ai-actor.ts";

/**
 * Two pages the model found to be about different things, kept in that night's
 * summary (memory_upkeep_run) as [id, id], in the order of the ids.
 */
export async function keepApart(db: Db, day: string, a: string, b: string) {
  const pair = JSON.stringify([[a, b].sort()]);
  await db
    .update(s.memoryUpkeepRun)
    .set({
      summary: sql`jsonb_set(${s.memoryUpkeepRun.summary}, '{keptApart}', coalesce(${s.memoryUpkeepRun.summary} -> 'keptApart', '[]'::jsonb) || ${pair}::jsonb)`,
    })
    .where(eq(s.memoryUpkeepRun.dayBerlin, day));
}

/** For the pages `a` and `b` of a query: kept apart, and neither changed since. */
export const keptApart = sql`exists (
  select 1 from memory_upkeep_run kept
  where kept.summary -> 'keptApart' @> jsonb_build_array(jsonb_build_array(least(a.id, b.id)::text, greatest(a.id, b.id)::text))
    and a.updated_at <= kept.ran_at and b.updated_at <= kept.ran_at
)`;

/**
 * Pages with a history entry that is newer than their last source check. An
 * entry alone does not change the page. The check's own corrections are no
 * source for it, so they do not count.
 */
export async function pagesWithNewEntries(db: Db) {
  const rows = await db
    .selectDistinct({ id: s.doc.id })
    .from(s.doc)
    .innerJoin(s.docEntry, eq(s.docEntry.docId, s.doc.id))
    .innerJoin(s.actor, eq(s.actor.id, s.docEntry.actorId))
    .where(
      and(
        eq(s.docEntry.reviewState, "accepted"),
        sql`greatest(${s.docEntry.createdAt}, ${s.docEntry.reviewedAt}) > ${s.doc.factCheckedAt}`,
        sql`not ${aiIdentity}`,
      ),
    );
  return new Set(rows.map((row) => row.id));
}
