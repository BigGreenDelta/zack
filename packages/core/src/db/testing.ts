import { createHash, randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { readdir, readFile, rename, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { PGlite } from "@electric-sql/pglite";
import { pg_trgm } from "@electric-sql/pglite/contrib/pg_trgm";
import { sql } from "drizzle-orm";
import { drizzle } from "drizzle-orm/pglite";
import { migrate } from "drizzle-orm/pglite/migrator";
import { installAcl } from "../acl/install.ts";
import { areaIds } from "../area-definitions.ts";
import { initializeAreas } from "../areas.ts";
import { installBuiltInPlaybooks } from "../ops/playbooks-install.ts";
import type { Db } from "./index.ts";
import { migrationsFolder } from "./index.ts";
import { oursMigrations } from "./ours.ts";
import * as schema from "./schema.ts";

/**
 * An empty database after all migrations. The first test file of a run that
 * needs one migrates it and leaves a copy in the run's own ZACK_TEST_HOME
 * (vitest.config.ts); the others start from the copy, which halves their
 * setup. Its name carries the migrations, so an edited one is run again.
 */
async function migratedClient() {
  const home = process.env.ZACK_TEST_HOME;
  const hash = createHash("sha256");
  const ours = oursMigrations(migrationsFolder);
  for (const folder of [migrationsFolder, ours.migrationsFolder]) {
    const files = (await readdir(folder)).filter((file) =>
      file.endsWith(".sql"),
    );
    for (const file of [...files.sort(), "meta/_journal.json"])
      hash.update(await readFile(join(folder, file)));
  }
  const copy =
    home && join(home, `migrated-${hash.digest("hex").slice(0, 16)}.tar`);
  if (copy && existsSync(copy))
    return new PGlite({
      extensions: { pg_trgm },
      // Read whole: another worker may put its own copy in place meanwhile.
      loadDataDir: new Blob([await readFile(copy)]),
    });
  const client = new PGlite({ extensions: { pg_trgm } });
  await migrate(drizzle(client), { migrationsFolder });
  await migrate(drizzle(client), ours);
  await installAcl(drizzle(client, { schema }));
  // The author's tests let every member and agent do everything in every
  // project. Where nothing is set they still may; our own tests of the rules
  // take this back (`hideProjects`).
  await client.exec(standard(3));
  if (copy) {
    // Written aside and renamed: another worker never reads half a file.
    const draft = `${copy}.${randomUUID()}`;
    const data = await client.dumpDataDir("none");
    await writeFile(draft, Buffer.from(await data.arrayBuffer()));
    await rename(draft, copy);
  }
  return client;
}

const standard = (level: number) =>
  `create or replace function acl.standard() returns int language sql immutable as $$ select ${level} $$`;
/** The real rules: a project is hidden until somebody shares it. */
export const hideProjects = (db: Db) => db.execute(sql.raw(standard(0)));

export async function createTestDb() {
  const client = await migratedClient();
  let sent: string[] | undefined;
  const db = drizzle(client, {
    schema,
    logger: { logQuery: (query) => sent?.push(query) },
  });
  await installBuiltInPlaybooks(db);
  // Tests that schedule work after commit must settle it before closing PGlite.
  const jobs: Promise<void>[] = [];
  return {
    db,
    /** The statements `run` sends, for a bound that must not grow with rows. */
    async statements(run: () => Promise<unknown>) {
      sent = [];
      try {
        await run();
        return sent;
      } finally {
        sent = undefined;
      }
    },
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
