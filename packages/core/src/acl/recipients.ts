import { type SQLWrapper, sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import type { Actor } from "../ops/define.ts";
import { readAs } from "./identity.ts";

/**
 * For what the server sends or reads on its own: a push, a Slack message, a
 * digest, the prompt of a model. No operation runs there, so no rule of the
 * database applies by itself: these ask on behalf of the person it is for.
 */

/** Someone in no group: what they may read, everyone may. */
export const nobody = "00000000-0000-0000-0000-000000000000";

const off = () => process.env.ZACK_ACL === "off";

/** "channel" is a chat's, such as `project:web` or `task:12`. */
export type Subject =
  | "task"
  | "project"
  | "idea"
  | "crm_contact"
  | "asset"
  | "routine"
  | "doc"
  | "comment"
  | "meeting"
  | "request"
  | "time_entry"
  | "inbox_item"
  | "channel";

/** Whether this person, or agent, may read one record. One short query. */
export async function mayRead(
  db: Db,
  who: string,
  subject: Subject,
  id: string,
): Promise<boolean> {
  return may(db, who, subject, id, 1);
}
/** Whether this person, or agent, may change one record. */
export async function mayEdit(
  db: Db,
  who: string,
  subject: Subject,
  id: string,
): Promise<boolean> {
  return may(db, who, subject, id, 2);
}
async function may(
  db: Db,
  who: string,
  subject: Subject,
  id: string,
  level: 1 | 2,
) {
  if (off()) return true;
  const [row] = resultRows<{ may: boolean }>(
    await db.execute(
      sql`select acl.may(${who}::uuid, ${subject}, ${id}, ${level}) as may`,
    ),
  );
  return row?.may === true;
}

/** Whether any project is hidden from this person or agent. */
export async function hidesFrom(db: Db, who: string): Promise<boolean> {
  if (off()) return false;
  const [row] = resultRows<{ hides: boolean }>(
    await db.execute(sql`select acl.hides(${who}::uuid) as hides`),
  );
  return row?.hides === true;
}

/** The projects in which this person or agent may change nothing. */
export async function lockedFor(db: Db, who: string): Promise<Set<string>> {
  if (off()) return new Set();
  return new Set(
    resultRows<{ id: string }>(
      await db.execute(sql`select acl.locked_for(${who}::uuid) as id`),
    ).map(({ id }) => id),
  );
}

/** Runs a read of the server's with the rights of the person it is for. */
export function readFor<T>(db: Db, who: string, run: (db: Db) => Promise<T>) {
  return readAs({ db, actor: { id: who } as Actor, via: "api" }, run);
}

/**
 * For a text that ends up on a page: a record may be quoted there only if
 * whoever reads the page may read the record too. It is in no closed project,
 * or in the page's own.
 */
export const quotableOn = (
  kind: "task" | "source" | "comment" | "doc" | "doc_entry",
  id: SQLWrapper | string,
  docId: string,
) =>
  off()
    ? sql`true`
    : sql`not exists (select ${sql.raw(`acl.in_${kind}`)}(${id}) except select acl.in_doc(${docId}))`;

/**
 * What a push is about, by its tag: its text names the subject. A tag that is
 * not listed goes only to people from whom nothing is hidden, so a new kind
 * of push of the author's is safe until it is added here.
 */
const tags: [RegExp, Subject | "num:task" | "num:idea" | null][] = [
  [/^zack-task-(\d+)$/, "num:task"],
  [/^zack-idea-(\d+)-/, "num:idea"],
  [/^zack-request-([0-9a-f-]{36})/, "request"],
  [/^zack-relay-(.+)$/, "channel"],
  [/^zack-meeting-([0-9a-f-]{36})$/, "meeting"],
  [/^zack-budget-([0-9a-f-]{36})-/, "project"],
  [/^zack-page-([0-9a-f-]{36})$/, "inbox_item"],
  [/^zack-time-runaway-([0-9a-f-]{36})$/, "time_entry"],
  // Its text names only what the person may read (preferences.ts).
  [/^zack-time-reminder-()/, null],
  // The same for the tasks of someone switched off (switched-off.ts).
  [/^zack-off-()/, null],
  // About the person's own agents, keys and devices.
  [/^zack-(?:agent|pairing|key-ended|push-test)()/, null],
];

/** Whether a push may go to this person, checked when it is sent. */
export async function mayPush(
  db: Db,
  who: string,
  tag: string,
): Promise<boolean> {
  if (!(await hidesFrom(db, who))) return true;
  for (const [pattern, subject] of tags) {
    const ref = pattern.exec(tag)?.[1];
    if (ref === undefined) continue;
    if (subject === null) return true;
    if (!subject.startsWith("num:"))
      return mayRead(db, who, subject as Subject, ref);
    const table = subject === "num:task" ? "task" : "idea";
    const [row] = resultRows<{ id: string }>(
      await db.execute(
        sql`select id from ${sql.identifier(table)} where num = ${Number(ref)}`,
      ),
    );
    return !row || mayRead(db, who, table, row.id);
  }
  return false;
}
export const knownPush = (tag: string) =>
  tags.some(([pattern]) => pattern.test(tag));

/** Whether two pages are read by the same people: in the same closed project, or in none. */
export async function sameReaders(db: Db, first: string, second: string) {
  if (off()) return true;
  const [row] = resultRows<{ same: boolean }>(
    await db.execute(
      sql`select not exists (select acl.in_doc(${first}::uuid) except select acl.in_doc(${second}::uuid))
        and not exists (select acl.in_doc(${second}::uuid) except select acl.in_doc(${first}::uuid)) as same`,
    ),
  );
  return row?.same === true;
}
