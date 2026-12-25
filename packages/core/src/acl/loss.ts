import { sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";

/**
 * What was kept for people who just lost a project, and for their agents: the
 * answers of their last day's calls, repeated when a call is retried, and
 * mentions in a chat nobody has delivered yet. The digest needs nothing: its
 * lines are checked whenever it is read (`readableDigest`).
 */
export async function forget(db: Db, people: string[]) {
  if (!people.length) return;
  const who = sql`(select id from actor where id = any(${`{${people.join(",")}}`}::uuid[]) or owner_id = any(${`{${people.join(",")}}`}::uuid[]))`;
  // The entry stays, so a retry does not write twice; only its answer goes.
  await db.execute(
    sql`update idempotency_key set result = '{"withheld": true}' where op <> 'code.apply.batch' and actor_id in ${who}`,
  );
  await db.execute(
    sql`delete from agent_signal where kind = 'mention' and task_id is null and request_id is null and agent_id in ${who}`,
  );
}

const off = () => process.env.ZACK_ACL === "off";

/** A digest's lines without those about something the reader may not see. */
export const readableLines = <T>(lines: T) =>
  off() ? lines : (sql`acl.readable_lines(${lines})` as unknown as T);
/** The same for its text, which repeats the lines. */
export const readableSummary = <T>(summary: T, lines: unknown) =>
  off()
    ? summary
    : (sql`acl.readable_summary(${summary}, ${lines})` as unknown as T);
