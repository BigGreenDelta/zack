import { is, sql } from "drizzle-orm";
import { PgTransaction } from "drizzle-orm/pg-core";
import { type Db, resultRows } from "../db/index.ts";
import { OpError } from "../errors.ts";
import type { OpContext } from "../ops/define.ts";
import { memberRole } from "./install.ts";

type Who = Pick<OpContext, "db" | "actor" | "via">;

/** Reads that need the text indexes: see acl_read in install.ts. */
const searches = new Set(["search"]);

/**
 * The scheduler works for everyone. ZACK_ACL=off is the emergency exit (see
 * install.ts); "always" is for tests: everyone runs with the limited role.
 */
const unlimited = (ctx: Who) =>
  ctx.via === "system" || process.env.ZACK_ACL === "off";

async function enter(tx: Db, ctx: Who, path = "public") {
  const names = [
    "zack.actor",
    "zack.hidden",
    "zack.locked",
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
  await tx.execute(
    sql`select set_config('role', case when acl.enter(${ctx.actor.id}::uuid) then ${memberRole} when ${process.env.ZACK_ACL === "always"} then ${memberRole} else 'none' end, true) as role, set_config('search_path', ${path}, true)`,
  );
  return () =>
    tx.execute(
      sql`select ${sql.join(
        names.map(
          (name) => sql`set_config(${name}, ${before?.[name] ?? ""}, true)`,
        ),
        sql`, `,
      )}, set_config('role', ${before?.role ?? "none"}, true)`,
    );
}

function explain(error: unknown): unknown {
  const cause =
    error && typeof error === "object" && "cause" in error
      ? error.cause
      : error;
  return cause &&
    typeof cause === "object" &&
    "code" in cause &&
    cause.code === "42501"
    ? new OpError(
        "forbidden",
        "You cannot change this here.",
        "Choose a project you may edit, or ask a workspace owner for access.",
      )
    : error;
}

/** Whether this reader may learn that something changed (the live stream). */
export function mayHear(
  ctx: Who,
  event: { id: string; op?: string; audience?: readonly string[] },
) {
  // An agent does not learn that its person changed the groups.
  if (event.op?.startsWith("group.") && ctx.actor.kind !== "human")
    return Promise.resolve(false);
  // Chat names its readers itself.
  if (event.audience || !/^[0-9a-f]{8}-/.test(event.id))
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

/** Runs one step of a transaction with the caller's own rights. */
export async function actAs<T>(ctx: Who, run: () => Promise<T>): Promise<T> {
  if (unlimited(ctx)) return run();
  const leave = await enter(ctx.db, ctx);
  try {
    const result = await run();
    await leave();
    return result;
  } catch (error) {
    // A failed statement rolls the settings back with the transaction.
    await leave().catch(() => undefined);
    throw explain(error);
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
  if (is(ctx.db, PgTransaction))
    return actAs(ctx, () => run(ctx.db, undefined));
  // Nothing is closed to this caller: the pool answers in parallel, as
  // without groups. This one question is all it costs.
  if (process.env.ZACK_ACL !== "always") {
    const [row] = resultRows<{ limited: boolean }>(
      await ctx.db.execute(
        sql`select acl.enter(${ctx.actor.id}::uuid) as limited`,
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
  await open();
  try {
    return await run(db, async (wait) => {
      await close();
      try {
        return await wait();
      } finally {
        await open();
      }
    });
  } catch (error) {
    throw explain(error);
  } finally {
    await close();
  }
}
