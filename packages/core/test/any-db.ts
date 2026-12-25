import { randomUUID } from "node:crypto";
import postgres from "postgres";
import { createDb } from "../src/db/index.ts";
import { createTestDb, hideProjects } from "../src/db/testing.ts";

/**
 * A database with the real rules: a project is hidden until it is shared. On
 * the server ZACK_TEST_POSTGRES_URL names, where there is one, else in memory.
 */
export async function realRules() {
  const url = process.env.ZACK_TEST_POSTGRES_URL;
  if (!url) {
    const memory = await createTestDb();
    await hideProjects(memory.db);
    return { db: memory.db, close: memory.close };
  }
  const name = `zack_rules_${randomUUID().replaceAll("-", "")}`;
  const admin = postgres(url, { max: 1 });
  await admin.unsafe(`create database ${name}`);
  const target = new URL(url);
  target.pathname = `/${name}`;
  const connection = createDb(target.href);
  await connection.migrate();
  return {
    db: connection.db,
    async close() {
      await connection.close();
      await admin.unsafe(`drop database ${name} with (force)`);
      await admin.end();
    },
  };
}
