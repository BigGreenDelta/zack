import { fileURLToPath } from "node:url";
import { sql } from "drizzle-orm";
import type { PgDatabase, PgQueryResultHKT } from "drizzle-orm/pg-core";
import { drizzle } from "drizzle-orm/postgres-js";
import { migrate } from "drizzle-orm/postgres-js/migrator";
import postgres from "postgres";
import { installBuiltInPlaybooks } from "../ops/playbooks-builtin.ts";
import * as schema from "./schema.ts";

export type Db = PgDatabase<PgQueryResultHKT, typeof schema>;
export const migrationsFolder = fileURLToPath(
  new URL("./migrations/", import.meta.url),
);

export function createDb(url: string) {
  const client = postgres(url, { prepare: false, onnotice: () => {} });
  const db = drizzle(client, { schema });
  return {
    db,
    migrate: async (folder = migrationsFolder) => {
      // Hold the lock on a dedicated connection while Drizzle applies the migration.
      const connection = postgres(url, { max: 1, onnotice: () => {} });
      const lockDb = drizzle(connection);
      try {
        await lockDb.execute(sql`select pg_advisory_lock(60217001)`);
        await db.execute(sql`create extension if not exists pg_trgm`);
        await migrate(db, { migrationsFolder: folder });
        await installBuiltInPlaybooks(db);
      } finally {
        await connection.end();
      }
    },
    close: () => client.end({ timeout: 5 }),
  };
}

export async function writeTransaction<T>(db: Db, run: (tx: Db) => Promise<T>) {
  return db.transaction(async (tx) => {
    // All domain writes share the lock, including the scheduler and auth provisioning.
    await tx.execute(sql`select pg_advisory_xact_lock(60217002)`);
    return run(tx);
  });
}

/**
 * A write transaction whose nested operations defer their live events and
 * background jobs until this transaction has committed. On rollback, none run.
 */
export async function deferredTransaction<T>(
  db: Db,
  run: (tx: Db, deferred: ((db: Db) => void)[]) => Promise<T>,
) {
  const deferred: ((db: Db) => void)[] = [];
  const result = await writeTransaction(db, (tx) => run(tx, deferred));
  for (const settle of deferred) settle(db);
  return result;
}
