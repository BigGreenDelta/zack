import { and, eq, lt } from "drizzle-orm";
import type { Db } from "./db/index.ts";
import * as s from "./db/schema.ts";

export const languages = ["en", "de"] as const;
export type Language = (typeof languages)[number];

/**
 * Workspaces whose first person arrived before English became the default
 * keep German; every workspace started later speaks English.
 */
const englishDefaultSince = "2026-12-09T00:00:00Z";

/**
 * SPRACHEN: the single place that decides which language a mail goes out in.
 * The `sprachen` branch replaces this with the person's own language, then
 * the workspace default (German for existing workspaces by migration), then
 * English. Until then there is no language setting, so the workspace's age
 * stands in for its default and every recipient gets that.
 */
export async function recipientLanguage(
  db: Db,
  _email?: string,
): Promise<Language> {
  const [existing] = await db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(
      and(
        eq(s.actor.kind, "human"),
        lt(s.actor.createdAt, englishDefaultSince),
      ),
    )
    .limit(1);
  return existing ? "de" : "en";
}
