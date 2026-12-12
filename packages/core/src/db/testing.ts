import { PGlite } from "@electric-sql/pglite";
import { pg_trgm } from "@electric-sql/pglite/contrib/pg_trgm";
import { drizzle } from "drizzle-orm/pglite";
import { migrate } from "drizzle-orm/pglite/migrator";
import { areaIds } from "../area-definitions.ts";
import { initializeAreas } from "../areas.ts";
import { installBuiltInPlaybooks } from "../ops/playbooks-install.ts";
import type { Db } from "./index.ts";
import { migrationsFolder } from "./index.ts";
import * as schema from "./schema.ts";

export async function createTestDb() {
  const client = new PGlite({ extensions: { pg_trgm } });
  const db = drizzle(client, { schema });
  await migrate(db, { migrationsFolder });
  await installBuiltInPlaybooks(db);
  // Tests that schedule work after commit must settle it before closing PGlite.
  const jobs: Promise<void>[] = [];
  return {
    db,
    background: (job: Promise<void>) => {
      jobs.push(job);
    },
    async close() {
      try {
        await Promise.all(jobs);
      } finally {
        await client.close();
      }
    },
  };
}

export function enableTestAreas(db: Db) {
  return initializeAreas(db, areaIds.join(","));
}
