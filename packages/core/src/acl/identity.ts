import { is, sql } from "drizzle-orm";
import { PgTransaction } from "drizzle-orm/pg-core";
import { type Db, resultRows } from "../db/index.ts";
import type { OpContext } from "../ops/define.ts";
import { memberRole, pointerFields } from "./install.ts";
import { needsLevel } from "./words.ts";

/** The handles `readAs` gives out. */
const inside = new WeakSet<Db>();

type Who = Pick<OpContext, "db" | "actor" | "via">;

/** Reads that need the text indexes: see acl_read in install.ts. */
const searches = new Set(["search", "palette.search", "prime"]);

/**
 * The scheduler works for everyone. ZACK_ACL=off is the emergency exit (see
 * install.ts); "always" is for tests: everyone runs with the limited role.
 */
const unlimited = (ctx: Who) =>
  ctx.via === "system" || process.env.ZACK_ACL === "off";

async function enter(tx: Db, ctx: Who, path = "public", reading = false) {
  const names = [
    "zack.actor",
    "zack.hidden",
    "zack.locked",
    "zack.fixed",
    "zack.known",
    "zack.free",
    "zack.outside",
    "search_path",
  ];
  // A nested call (one operation calling another) runs as a member already;
  // the full role computes the rights, so step back to it first.
  const [before] = resultRows<Record<string, string | null>>(
    await tx.execute(
      sql`select current_setting('role') as role, ${sql.join(
        names.map(
          (name) =>
            sql`current_setting(${name}, true) as ${sql.identifier(name)}`,
        ),
        sql`, `,
      )}, set_config('role', 'none', true) as reset`,
    ),
  );
  const [entered] = resultRows<{ role: string }>(
    await tx.execute(
      sql`select set_config('role', case when acl.enter(${ctx.actor.id}::uuid, ${reading || !!before?.["zack.known"]}) then ${memberRole} when ${process.env.ZACK_ACL === "always"} then ${memberRole} else 'none' end, true) as role, set_config('search_path', ${path}, true)`,
    ),
  );
  const leave = () =>
    tx.execute(
      sql`select ${sql.join(
        names.map(
          (name) => sql`set_config(${name}, ${before?.[name] ?? ""}, true)`,
        ),
        sql`, `,
      )}, set_config('role', ${before?.role ?? "none"}, true)`,
    );
  return { leave, limited: entered?.role === memberRole };
}

const plain = (value: unknown): value is Record<string, unknown> =>
  !!value &&
  typeof value === "object" &&
  [Object.prototype, null].includes(Object.getPrototypeOf(value));
const isId = (key: string, value: unknown): value is string =>
  (pointerFields.has(key) || inJson.has(key)) &&
  typeof value === "string" &&
  /^[0-9a-f-]{36}$/.test(value);

/** What a model suggests on a source, each for a project named by its address. */
const suggested = new Set(["projectStatusSuggestions", "timelineSuggestions"]);
/** Ids kept in JSON too: the rows of a week, what a key or a hand-over is for. */
const inJson = new Set(["taskId", "projectId", "workTaskId"]);

/**
 * An answer without the ids of hidden records: a subproject with rules of its
 * own still names its hidden parent, a task the page of its playbook. A copy,
 * because the history keeps the rows themselves.
 */
async function conceal<T>(db: Db, answer: T): Promise<T> {
  const found = new Set<string>();
  const listed = new Set<string>();
  const collect = (value: unknown) => {
    if (Array.isArray(value)) value.forEach(collect);
    else if (plain(value))
      for (const [key, item] of Object.entries(value))
        if (isId(key, item)) found.add(item);
        else {
          if (suggested.has(key) && Array.isArray(item))
            for (const entry of item) listed.add(entry?.project);
          collect(item);
        }
  };
  collect(answer);
  if (!found.size && !listed.size) return answer;
  const hidden = new Set(
    resultRows<{ id: string }>(
      await db.execute(
        sql`select acl.concealed(${`{${[...found].join(",")}}`}::uuid[]) as id`,
      ),
    ).map(({ id }) => id),
  );
  // Under the caller's role: only what is in sight.
  const open = new Set(
    listed.size
      ? resultRows<{ slug: string }>(
          await db.execute(
            sql`select slug from project where slug in (select jsonb_array_elements_text(${JSON.stringify([...listed])}::text::jsonb))`,
          ),
        ).map(({ slug }) => slug)
      : [],
  );
  const closed = listed.size > open.size;
  if (!hidden.size && !closed) return answer;
  const copy = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(copy);
    if (!plain(value)) return value;
    const row = Object.fromEntries(
      Object.entries(value).map(([key, item]) => [
        key,
        isId(key, item) && hidden.has(item)
          ? null
          : copy(
              suggested.has(key) && Array.isArray(item)
                ? item.filter((entry) => open.has(entry?.project))
                : item,
            ),
      ]),
    );
    // The address goes with the project it names.
    if (value.promotedProjectId && !row.promotedProjectId && row.promotedSlug)
      row.promotedSlug = null;
    return row;
  };
  return copy(answer) as T;
}

/** What a rule of the database refused, in words: which level, and who gives it. */
function explain(ctx: Who, error: unknown): unknown {
  const cause =
    error && typeof error === "object" && "cause" in error
      ? error.cause
      : error;
  if (
    !cause ||
    typeof cause !== "object" ||
    !("code" in cause) ||
    cause.code !== "42501"
  )
    return error;
  const reason = "message" in cause ? String(cause.message) : "";
  if (reason.includes('policy for table "project"'))
    return needsLevel("create", ctx.actor);
  return needsLevel(
    reason === "acl: admin" || reason.includes('for table "ours_task_field"')
      ? "admin"
      : "edit",
    ctx.actor,
  );
}

/** Operations that change who may see which project. */
export const aboutRights = /^(group|access)\./;

/** Whether this reader may learn that something changed (the live stream). */
export function mayHear(
  ctx: Who,
  event: { id: string; op: string; audience?: readonly string[] },
) {
  const agent = ctx.actor.kind === "agent";
  // Who may see what is not for agents, not even that it changed.
  if (agent && aboutRights.test(event.op)) return Promise.resolve(false);
  // "Look again" after a page was hidden is for a person's screen. An agent with
  // fewer projects would learn that something moved between closed ones.
  if (agent && event.op === "doc.changed") return Promise.resolve(false);
  // An audience is people. An agent hears its person's updates, but can have
  // fewer projects.
  if ((event.audience && !agent) || !/^[0-9a-f]{8}-/.test(event.id))
    return Promise.resolve(true);
  return readAs(ctx, async (db) => {
    // Back on the pool: nothing is closed to this reader.
    if (db === ctx.db && !is(db, PgTransaction)) return true;
    const [row] = resultRows<{ open: boolean }>(
      await db.execute(sql`select acl.event_open(${event.id}::uuid) as open`),
    );
    return row?.open === true;
  });
}

/**
 * Runs one step with the server's rights: limited callers cannot read the
 * tables of rights. The step decides itself what its caller may do.
 */
export async function asServer<T>(db: Db, run: () => Promise<T>): Promise<T> {
  const [before] = resultRows<{ role: string }>(
    await db.execute(sql`select current_setting('role') as role`),
  );
  if (before?.role !== memberRole) return run();
  const as = (role: string) =>
    db.execute(sql`select set_config('role', ${role}, true)`);
  await as("none");
  try {
    const result = await run();
    await as(memberRole);
    return result;
  } catch (error) {
    // After a failed statement the transaction rolls the role back.
    await as(memberRole).catch(() => undefined);
    throw error;
  }
}

/** Runs one step of a transaction with the caller's own rights. */
export async function actAs<T>(ctx: Who, run: () => Promise<T>): Promise<T> {
  if (unlimited(ctx)) return run();
  const { leave, limited } = await enter(ctx.db, ctx);
  try {
    const result = await run();
    const answer = limited ? await conceal(ctx.db, result) : result;
    await leave();
    return answer;
  } catch (error) {
    // A failed statement rolls the settings back with the transaction.
    await leave().catch(() => undefined);
    throw explain(ctx, error);
  }
}

/**
 * Runs a read with the caller's own rights, in a transaction of its own. What
 * a read stores along the way (a settled deadline) is kept even when it ends
 * in an error, as before.
 *
 * `pause` is for a read that waits: it gives the connection and every lock
 * back while waiting and looks the rights up again afterwards.
 */
export async function readAs<T>(
  ctx: Who,
  run: (db: Db, pause: OpContext["pause"]) => Promise<T>,
  name = "",
): Promise<T> {
  if (unlimited(ctx)) return run(ctx.db, undefined);
  // Also a read that calls another one: it is inside a transaction already.
  if (is(ctx.db, PgTransaction) || inside.has(ctx.db))
    return actAs(ctx, () => run(ctx.db, undefined));
  // Nothing is closed to this caller: the pool answers in parallel, as
  // without groups. This one question is all it costs.
  if (process.env.ZACK_ACL !== "always") {
    const [row] = resultRows<{ limited: boolean }>(
      await ctx.db.execute(
        sql`select not acl.free(${ctx.actor.id}::uuid) as limited`,
      ),
    );
    if (row?.limited === false) return run(ctx.db, undefined);
  }
  let current: Db | undefined;
  let commit = () => {};
  let ended: Promise<unknown> = Promise.resolve();
  const open = () =>
    new Promise<void>((ready, failed) => {
      ended = ctx.db
        .transaction(async (tx) => {
          await enter(
            tx,
            ctx,
            searches.has(name) ? "acl_read, public" : "public",
            true,
          );
          current = tx;
          await new Promise<void>((resolve) => {
            commit = resolve;
            ready();
          });
        })
        .catch(failed);
    });
  const close = async () => {
    current = undefined;
    commit();
    await ended;
  };
  const db = new Proxy(ctx.db, {
    get(_target, key) {
      if (!current) throw new Error("A read used the database after it ended.");
      const value = Reflect.get(current, key, current);
      return typeof value === "function" ? value.bind(current) : value;
    },
  });
  inside.add(db);
  await open();
  try {
    const result = await run(db, async (wait) => {
      await close();
      try {
        return await wait();
      } finally {
        await open();
      }
    });
    return await conceal(db, result);
  } catch (error) {
    throw explain(ctx, error);
  } finally {
    await close();
  }
}
