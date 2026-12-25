import { sql } from "drizzle-orm";
import type { OpKind } from "../contract.ts";
import { type Db, resultRows } from "../db/index.ts";
import { OpError } from "../errors.ts";
import type { Actor } from "../ops/define.ts";
import { asServer } from "./identity.ts";

/**
 * What an agent with its own projects may write. Clients, playbooks, keys and
 * settings belong to no project, so no rule of the database covers them. A new
 * operation is refused until it is added here: only one that writes to a
 * project (the rules then check which), to the agent's own requests and inbox,
 * or about its own session and runner. Disconnecting itself needs no entry.
 */
export const allowed = new Set([
  ...of("task", "create update status claim stand release assign decline"),
  ...of("task", "block unblock answer approve reject extend restore delete"),
  ...of("task", "link unlink"),
  ...of("comment", "add delete"),
  ...of("todo", "plan"),
  ...of("project", "create update status archive restore"),
  ...of("timeline", "add remove"),
  ...of("doc", "create update edit move archive restore remember verify"),
  ...of("doc", "import playbook report"),
  ...of("source", "ingest voice retry"),
  ...of("time", "start stop add update delete split bulk_update bulk_delete"),
  ...of("idea", "create update stage reopen vote unvote rate unrate"),
  ...of("idea", "comment.add comment.delete"),
  ...of("assumption", "add update remove"),
  ...of("experiment", "create update start conclude"),
  ...of("evidence", "add update remove"),
  ...of("asset", "create update archive metric metric_delete rate"),
  ...of("link", "add remove"),
  ...of("win", "add update remove"),
  ...of("routine", "create update pause resume remove run"),
  ...of("request", "ask answer ack prompt handoff claim deliver return stop"),
  ...of("request", "approval takeover clarify consume"),
  ...of("secret", "get"),
  ...of("inbox", "clear"),
  ...of("session", "touch receive receipt"),
  ...of("run", "start heartbeat finish cancel resume continue acknowledge"),
  ...of("worker", "pulse"),
  // Over HTTP (crm.ts, files.ts). A contact belongs to a project; a file is
  // its uploader's alone until something in a project shows it.
  "crm",
  "file upload",
]);
function of(namespace: string, names: string) {
  return names.split(" ").map((name) => `${namespace}.${name}`);
}

const on = () => process.env.ZACK_ACL !== "off";

/** Whether this agent has projects of its own. */
async function hasOwn(db: Db, actor: Actor) {
  if (actor.kind !== "agent" || !on()) return false;
  const [row] = resultRows<{ own: boolean }>(
    await db.execute(sql`select acl.own_set(${actor.id}::uuid) as own`),
  );
  return row?.own === true;
}

async function editsAny(db: Db, agent: string) {
  const [row] = resultRows<{ some: boolean }>(
    await asServer(db, () =>
      db.execute(
        sql`select exists (select 1 from acl.levels(${agent}::uuid) where level = 2) as some`,
      ),
    ),
  );
  return row?.some === true;
}

/** The second half of `requireAccess`, read under the write lock. */
export async function requireOwnProjects(
  db: Db,
  actor: Actor,
  name: string,
  kind: OpKind,
) {
  if (kind === "read") return;
  if (name !== "file upload" && allowed.has(name)) return;
  if (!(await hasOwn(db, actor))) return;
  // Whoever may change nothing has no use for a file of their own.
  if (name === "file upload" && (await editsAny(db, actor.id))) return;
  throw new OpError(
    "forbidden",
    `This agent works only in its own projects; ${name} changes something outside them.`,
    "Call me to see your projects, or leave this step to your human.",
  );
}

/**
 * Whether the caller of this operation may change a page, not only read it.
 * Under the rules of the operation itself: see `enter` in identity.ts.
 */
export async function mayEditPage(db: Db, docId: string) {
  if (!on()) return true;
  const [row] = resultRows<{ may: boolean }>(
    await db.execute(
      sql`select case when coalesce(current_setting('zack.locked', true), '') = '' then true
        else not exists (select 1 from acl.below_doc(2) x where x = ${docId}::uuid) end as may`,
    ),
  );
  return row?.may === true;
}

/**
 * The projects of an agent that has its own, for the agent itself. Archived
 * ones too, as it still gets their tasks.
 */
export async function ownProjects(db: Db, actor: Actor) {
  if (!(await hasOwn(db, actor))) return undefined;
  return asServer(db, async () =>
    resultRows<{ project: string; level: "view" | "edit" }>(
      await db.execute(
        sql`select p.slug as project, case l.level when 2 then 'edit' else 'view' end as level
          from acl.levels(${actor.id}::uuid) l join project p on p.id = l.project_id
          where l.level > 0 order by p.archived_at is not null, p.sort, p.name`,
      ),
    ),
  );
}
