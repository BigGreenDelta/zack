import { eq, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { asServer } from "./identity.ts";

/** Rows that name a record inside a JSON column: `naming` in install.ts. */

/**
 * Before a project gets another address: a connection left there by an older
 * deletion goes if one that moves would be the same, or would then connect the
 * project with itself. The refusal would tell of it. No history, as below.
 */
export function clearAddress(db: Db, from: string, to: string) {
  const [old, next] = [`project:${from}`, `project:${to}`];
  return asServer(db, () =>
    db.execute(sql`delete from portfolio_link l where (l.from_ref in (${old}, ${next}) and l.to_ref in (${old}, ${next}))
      or exists (select 1 from portfolio_link m where m.label = l.label and (
        (m.from_ref = ${old} and l.from_ref = ${next} and m.to_ref = l.to_ref)
        or (m.to_ref = ${old} and l.to_ref = ${next} and m.from_ref = l.from_ref)))`),
  );
}

/**
 * A project got another address: proposals and suggestions follow it, and the
 * connections and wins that are still at the old one. The caller may not see
 * those: they also hang on a project hidden from them. At an address that is
 * gone they would be open to whoever sees that other project. No history, as
 * the caller would read there that they exist.
 */
export function renameReferences(db: Db, from: string, to: string) {
  return asServer(db, async () => {
    const [old, next] = [`project:${from}`, `project:${to}`];
    for (const column of ["from", "to"] as const)
      await db
        .update(s.portfolioLink)
        .set({ [column]: next })
        .where(eq(s.portfolioLink[column], old));
    await db.update(s.win).set({ of: next }).where(eq(s.win.of, old));
    await db.execute(
      sql`update meeting_proposal set payload = jsonb_set(payload, '{project}', to_jsonb(${to}::text)) where payload->>'project' = ${from}`,
    );
    for (const column of [sql`input`, sql`base`])
      await db.execute(sql`update portfolio_suggestion set ${column} = ${column}
          || case when ${column}->>'project' = ${from} then jsonb_build_object('project', ${to}::text) else '{}' end
          || case when ${column}->>'of' = ${`project:${from}`} then jsonb_build_object('of', ${`project:${to}`}::text) else '{}' end
        where ${column}->>'project' = ${from} or ${column}->>'of' = ${`project:${from}`}`);
  });
}

/**
 * Before a meeting's text is removed: what hangs on it and its owner may not
 * see goes or lets go too, without an entry in their history. Returns the
 * proposals among it. A suggestion made from the text of a closed project goes
 * with it: on its own it would be open to everyone.
 */
export function releaseSource(
  db: Db,
  meeting: { id: string; sourceId: string | null },
) {
  return asServer(db, async () => {
    const { sourceId } = meeting;
    const hidden = await db
      .delete(s.meetingProposal)
      .where(eq(s.meetingProposal.meetingId, meeting.id))
      .returning({ id: s.meetingProposal.id });
    if (sourceId && process.env.ZACK_ACL !== "off") {
      const closed = sql`(select id from portfolio_suggestion where source_id = ${sourceId}
        and exists (select acl.in_source(${sourceId}::uuid)))`;
      await db.execute(
        sql`delete from inbox_item where portfolio_suggestion_id in ${closed}`,
      );
      await db.execute(
        sql`delete from portfolio_suggestion where id in ${closed}`,
      );
    }
    if (sourceId)
      for (const table of [sql`portfolio_suggestion`, sql`idea`])
        await db.execute(
          sql`update ${table} set source_id = null where source_id = ${sourceId}`,
        );
    return hidden;
  });
}
