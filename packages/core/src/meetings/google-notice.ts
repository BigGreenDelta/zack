import { and, asc, desc, eq, isNull, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import type { Audit } from "../events.ts";
import { reconnectAction } from "../inbox-cards.ts";
import { googleMeetLostTitle } from "../inbox-copy.ts";
import { languageOfActor } from "../language.ts";
import { googleMeetNotice } from "./google-problem.ts";

type Connection = typeof s.meetingConnection.$inferSelect;

const googleNotices = and(
  eq(s.inboxItem.kind, "notice"),
  sql`${s.inboxItem.meta}->>'kind' = ${googleMeetNotice}`,
);

/**
 * One card per outage (`since`), for the workspace owner who connected Google,
 * else the first one: only an owner can connect it again. Put away, it does
 * not come back before Google worked in between.
 */
export async function noticeGoogleLost(
  db: Db,
  audit: Audit,
  connection: Connection,
  problem: string,
  since: string,
) {
  const [known] = await db
    .select()
    .from(s.inboxItem)
    .where(and(googleNotices, sql`${s.inboxItem.meta}->>'since' = ${since}`));
  if (known && (known.clearedAt || known.meta?.problem === problem)) return;
  const [person] = await db
    .select()
    .from(s.actor)
    .where(
      known
        ? eq(s.actor.id, known.actorId)
        : and(
            eq(s.actor.kind, "human"),
            eq(s.actor.role, "owner"),
            isNull(s.actor.disabledAt),
            isNull(s.actor.removedAt),
          ),
    )
    .orderBy(
      desc(eq(s.actor.id, connection.createdBy)),
      asc(s.actor.createdAt),
      asc(s.actor.id),
    )
    .limit(1);
  if (!person) return;
  audit.restrictTo([person.id]);
  const card = {
    title: googleMeetLostTitle(await languageOfActor(db, person)),
    meta: { kind: googleMeetNotice, since, problem },
  };
  if (known) await audit.update("inbox_item", known, card);
  else
    await audit.insert("inbox_item", {
      actorId: person.id,
      kind: "notice",
      action: reconnectAction,
      ...card,
    });
  await audit.flush("Google Meet needs to be connected again.");
}

/** Google works again, or nobody wants it to: nothing left to reconnect. */
export async function clearGoogleNotice(db: Db, audit: Audit, at: string) {
  for (const item of await db
    .select()
    .from(s.inboxItem)
    .where(and(googleNotices, isNull(s.inboxItem.clearedAt)))) {
    const own = audit.sibling();
    own.restrictTo([item.actorId]);
    await own.update("inbox_item", item, { clearedAt: at });
    await own.flush("Cleared the notice about Google Meet.");
    audit.adopt(own);
  }
}
