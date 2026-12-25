import { pgTable, text, uuid } from "drizzle-orm/pg-core";
import { actor } from "./schema.ts";

/**
 * Tables of this fork only; `schema.ts` stays the author's. A table name starts
 * with `ours_`. Import his tables from `./schema.ts` for a reference, but never
 * export them from here: the generator would create them a second time.
 * After a change: `bun run db:generate:ours --name=<what>`, see docs/OURS.md.
 */

/** How a person wants their Inbox; no row means the defaults. */
export const inboxSetting = pgTable("ours_inbox_setting", {
  actorId: uuid("actor_id")
    .primaryKey()
    .references(() => actor.id, { onDelete: "cascade" }),
  /** Suggestions for their pages: a card at once, or a line in the daily digest. */
  suggestions: text("suggestions", { enum: ["now", "daily"] })
    .notNull()
    .default("now"),
});
