import { PGlite } from "@electric-sql/pglite";
import { pg_trgm } from "@electric-sql/pglite/contrib/pg_trgm";
import { sql } from "drizzle-orm";
import { drizzle } from "drizzle-orm/pglite";
import { migrate } from "drizzle-orm/pglite/migrator";
import { installBuiltInPlaybooks } from "../ops/playbooks-builtin.ts";
import { migrationsFolder } from "./index.ts";
import * as schema from "./schema.ts";

export async function createTestDb() {
  const client = new PGlite({ extensions: { pg_trgm } });
  const db = drizzle(client, { schema });
  await db.execute(sql`create extension if not exists pg_trgm`);
  await migrate(db, { migrationsFolder });
  await installBuiltInPlaybooks(db);
  return { db, close: () => client.close() };
}
