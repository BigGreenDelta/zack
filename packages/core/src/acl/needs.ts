import { sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import type { OpContext } from "../ops/define.ts";
import { needsLevel } from "./words.ts";

/**
 * Which level a write needs in the project it writes to. PostgreSQL decides,
 * row by row (install.ts); this list says the same per operation, refuses the
 * Admin ones early with the project's name, and makes a new operation of the
 * author's fail a test until somebody has thought about it (needs.test.ts).
 *
 * - view: reading the project is enough
 * - edit: creates or changes content, wherever it belongs to a project
 * - admin: changes the project itself, its fields or its groups
 * - owner: for a workspace owner alone, whatever the project
 * - none: about no project (one's own settings, clients, keys, the workspace)
 */
export type Need = "view" | "edit" | "admin" | "owner" | "none";

const lists: Record<Need, [namespace: string, names: string][]> = {
  view: [
    ["doc", "pin report"],
    ["inbox", "clear"],
    ["time", "favourite_save favourite_delete"],
    ["session", "touch receive receipt"],
  ],
  edit: [
    ["actor", "mentions"],
    ["draft", "save publish discard ask"],
    ["task", "create update status claim stand release assign decline block"],
    ["task", "unblock answer approve reject extend restore link unlink delete"],
    ["comment", "add edit delete"],
    ["suggestion", "apply dismiss"],
    ["project", "status"],
    ["timeline", "add remove"],
    ["doc", "create update playbook edit move archive restore delete"],
    ["doc", "remember verify import import_review"],
    ["source", "ingest voice transcribe retry delete"],
    ["file", "delete"],
    ["tag", "delete"],
    ["run", "delete start heartbeat finish cancel resume continue acknowledge"],
    ["idea", "create update stage decide reopen archive approve reject delete"],
    [
      "idea",
      "vote unvote rate unrate promote comment.add comment.edit comment.delete",
    ],
    ["idea", "suggestion.apply suggestion.dismiss round.vote"],
    ["experiment", "create update start conclude delete"],
    ["asset", "create update archive delete metric metric_delete rate"],
    ["assumption", "add update remove"],
    ["evidence", "add update remove"],
    ["link", "add remove"],
    ["win", "add update remove"],
    ["routine", "create update pause resume remove run"],
    ["todo", "plan"],
    ["time", "start stop add update delete split set copy_week"],
    ["time", "submit approve reject reopen week_delete invoice uninvoice"],
    ["time", "rerate invoice_handoff resolve_runaway bulk_update bulk_delete"],
    ["time", "import import_revert"],
    ["request", "ask answer ack prompt handoff claim decide deliver return"],
    ["request", "stop approval takeover clarify consume"],
    ["meeting", "accept discard file add delete submit"],
    ["history", "revert"],
  ],
  admin: [
    ["project", "create update archive restore delete"],
    ["field", "add update archive restore group"],
    ["group", "project"],
  ],
  owner: [
    ["group", "create rename delete member"],
    ["agent", "rules"],
    ["task", "expiry"],
    ["line", "credential"],
    ["ai", "chore_picks chore_request chore_retry"],
  ],
  none: [
    ["area", "set"],
    ["inbox", "settings"],
    ["doc", "upkeep settings"],
    ["actor", "update"],
    ["agent", "create delete autonomy profile action-policy"],
    ["token", "create revoke"],
    ["invite", "create resend withdraw"],
    ["person", "remove"],
    ["client", "create update archive delete"],
    ["idea", "round.start round.close round.delete"],
    ["playbook", "create update copy archive delete"],
    ["connection", "decide update revoke pair"],
    ["push", "subscribe unsubscribe test"],
    ["language", "set"],
    ["worker", "pulse control set-default assign delivery"],
    ["time", "settings_update preferences_update absence_add"],
    ["time", "absence_delete"],
    ["time", "suggestion_dismiss export"],
    ["ai", "settings"],
    ["ai", "chore_switch chore_decide"],
    ["key", "group create update archive grant revoke rule move set import"],
    ["key", "restore erase reveal rewrap request fetch end extend"],
    ["key", "ssh-register"],
    ["secret", "get revoke"],
    ["meeting", "connect disconnect settings sync"],
    ["line", "connect update disconnect"],
    ["access", "limit"],
  ],
};

export const needs: ReadonlyMap<string, Need> = new Map([
  ["sweep", "none"],
  ...Object.entries(lists).flatMap(([need, groups]) =>
    groups.flatMap(([namespace, names]) =>
      names
        .split(" ")
        .map((name): [string, Need] => [`${namespace}.${name}`, need as Need]),
    ),
  ),
]);

/**
 * These need Admin (a new project without a parent: a workspace owner) only
 * for a part of what they can do; the database refuses that part.
 */
export const partlyAdmin: ReadonlyMap<string, string> = new Map([
  ["history.revert", "undoing a change that needed Admin"],
  ["idea.promote", "into a new project"],
  ["time.import", "making a project, or giving one a client"],
  ["client.delete", "taking the client off its projects"],
]);

/** The caller's level in one project, asked with the full role. */
async function levelIn(db: Db, who: string, slug: string) {
  const [row] = resultRows<{ name: string; level: number }>(
    await db.execute(
      sql`select p.name, l.level from project p join acl.levels(${who}::uuid) l on l.project_id = p.id where p.slug = ${slug}`,
    ),
  );
  return row;
}

/**
 * Refuses an Admin operation before it starts, under the lock of all writes.
 * Of a project the caller cannot see it says nothing: the operation itself
 * will not find it.
 */
export async function requireLevel(
  ctx: Pick<OpContext, "actor" | "via">,
  db: Db,
  name: string,
  input: unknown,
) {
  if (
    needs.get(name) !== "admin" ||
    ctx.via === "system" ||
    process.env.ZACK_ACL === "off"
  )
    return;
  const { slug, project, parent } = (input ?? {}) as Record<string, unknown>;
  const ref =
    name === "project.create"
      ? parent
      : name.startsWith("project.")
        ? slug
        : project;
  if (name === "project.create" && !ref) {
    const [row] = resultRows<{ free: boolean }>(
      await db.execute(sql`select acl.free(${ctx.actor.id}::uuid) as free`),
    );
    if (!row?.free) throw needsLevel("create", ctx.actor);
  }
  if (typeof ref !== "string") return;
  const found = await levelIn(db, ctx.actor.id, ref);
  if (found && found.level > 0 && found.level < 3)
    throw needsLevel(
      name === "project.create" ? "create" : "admin",
      ctx.actor,
      found.name,
    );
}
