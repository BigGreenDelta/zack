import { is, sql } from "drizzle-orm";
import { PgTransaction } from "drizzle-orm/pg-core";
import { type Db, resultRows } from "../db/index.ts";
import { OpError } from "../errors.ts";
import type { OpContext } from "../ops/define.ts";
import { memberRole } from "./install.ts";

type Who = Pick<OpContext, "db" | "actor" | "via" | "connectionId">;

/** The scheduler works for everyone; so does the trial's "off" switch. */
const unlimited = (ctx: Who) =>
  ctx.via === "system" || process.env.ZACK_ACL === "off";

async function enter(tx: Db, ctx: Who) {
  const names = ["actor", "connection", "hidden", "locked", "outside"];
  // A nested call (one operation calling another) runs as a member already;
  // the full role computes the rights, so step back to it first.
  const [before] = resultRows<Record<string, string | null>>(
    await tx.execute(
      sql`select current_setting('role') as role, ${sql.join(
        names.map(
          (name) =>
            sql`current_setting(${`zack.${name}`}, true) as ${sql.identifier(name)}`,
        ),
        sql`, `,
      )}, set_config('role', 'none', true) as reset`,
    ),
  );
  await tx.execute(
    sql`select acl.enter(${ctx.actor.id}::uuid, ${ctx.connectionId ?? null}::uuid), set_config('role', ${memberRole}, true)`,
  );
  return () =>
    tx.execute(
      sql`select ${sql.join(
        names.map(
          (name) =>
            sql`set_config(${`zack.${name}`}, ${before?.[name] ?? ""}, true)`,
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
): Promise<T> {
  if (unlimited(ctx)) return run(ctx.db, undefined);
  if (is(ctx.db, PgTransaction))
    return actAs(ctx, () => run(ctx.db, undefined));
  let current: Db | undefined;
  let commit = () => {};
  let ended: Promise<unknown> = Promise.resolve();
  const open = () =>
    new Promise<void>((ready, failed) => {
      ended = ctx.db
        .transaction(async (tx) => {
          await enter(tx, ctx);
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
