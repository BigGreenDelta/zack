import { randomBytes } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { sql } from "drizzle-orm";
import { drizzle } from "drizzle-orm/postgres-js";
import { migrate } from "drizzle-orm/postgres-js/migrator";
import postgres from "postgres";
import { describe, expect, it } from "vitest";
import { agentIdFor } from "../src/agent-handles.ts";
import {
  createDb,
  type Db,
  migrationsFolder,
  resultRows,
} from "../src/db/index.ts";
import { oursMigrations } from "../src/db/ours.ts";
import { actor } from "../src/db/schema.ts";
import { createTestDb } from "../src/db/testing.ts";
import { systemWrite } from "../src/meetings/arrive.ts";
import { aiIdentity } from "../src/ops/ai-actor.ts";

type Entry = { idx: number; when: number; tag: string };
const entries = (folder: string): Entry[] =>
  JSON.parse(readFileSync(join(folder, "meta", "_journal.json"), "utf8"))
    .entries;
const ours = oursMigrations(migrationsFolder);
const expected = {
  author: entries(migrationsFolder).length,
  ours: entries(ours.migrationsFolder).length,
};

async function applied(db: Db) {
  const [row] = resultRows<{ author: number; ours: number }>(
    await db.execute(sql`select
      (select count(*)::int from drizzle.__drizzle_migrations) as author,
      (select count(*)::int from drizzle.__drizzle_migrations_ours) as ours`),
  );
  return { author: row.author, ours: row.ours };
}

describe("our own migrations", () => {
  it("lists exactly its files, numbered in order with rising timestamps", () => {
    const listed = entries(ours.migrationsFolder);
    expect(listed.map((entry) => entry.tag)).toEqual(
      readdirSync(ours.migrationsFolder)
        .filter((file) => file.endsWith(".sql"))
        .map((file) => file.slice(0, -4))
        .sort(),
    );
    listed.forEach((entry, index) => {
      expect(entry.idx).toBe(index);
      if (index) expect(entry.when).toBeGreaterThan(listed[index - 1].when);
    });
  });

  it("runs in the test database, in a journal of its own", async () => {
    const test = await createTestDb();
    try {
      expect(await applied(test.db)).toEqual(expected);
    } finally {
      await test.close();
    }
  });
});

const admin = process.env.ZACK_TEST_POSTGRES_URL;

/** Runs when ZACK_TEST_POSTGRES_URL names a server that may create databases. */
describe.skipIf(!admin)("our own migrations on Postgres", () => {
  async function withDatabase(run: (url: string) => Promise<void>) {
    const name = `zack_t_${randomBytes(6).toString("hex")}`;
    const root = postgres(admin as string, { max: 1, onnotice: () => {} });
    const url = new URL(admin as string);
    url.pathname = `/${name}`;
    try {
      await root.unsafe(`create database ${name}`);
      await run(url.toString());
    } finally {
      await root.unsafe(`drop database if exists ${name} with (force)`);
      await root.end();
    }
  }

  it.each(["Zack KI", "Zack AI"])(
    "keeps the older author (%s) and preserves the other record",
    (older) =>
      withDatabase(async (url) => {
        const client = postgres(url, { max: 1, onnotice: () => {} });
        await migrate(drizzle(client), { migrationsFolder });
        const [old] =
          await client`insert into actor (kind,name,handle,created_at)
          values ('agent',${older},'zack-ki','2025-01-01') returning id`;
        const [later] = await client`insert into actor (kind,name,handle)
          values ('agent',${older === "Zack KI" ? "Zack AI" : "Zack KI"},'later') returning id`;
        await client.end();
        const connection = createDb(url);
        try {
          await connection.migrate();
          const { db } = connection;
          expect(await db.select().from(actor).where(aiIdentity)).toMatchObject(
            [{ id: old.id, name: "Zack AI" }],
          );
          expect(await agentIdFor(db, "later")).toBe(later.id);
          expect(await agentIdFor(db, "zack-ki")).toBe(old.id);
        } finally {
          await connection.close();
        }
      }),
    60_000,
  );

  it.each([false, true])(
    "renames the AI author in place across restarts (handle taken: %s)",
    (taken) =>
      withDatabase(async (url) => {
        const client = postgres(url, { max: 1, onnotice: () => {} });
        await migrate(drizzle(client), { migrationsFolder });
        const [old] =
          await client`insert into actor (kind,name,handle) values ('agent','Zack KI','zack-ki') returning id`;
        if (taken)
          await client`insert into actor (kind,name,handle) values ('human','Zack AI','zack-ai')`;
        await client.end();
        const connection = createDb(url);
        const { db } = connection;
        try {
          await connection.migrate();
          const [row] = await db.select().from(actor).where(aiIdentity);
          expect(row).toMatchObject({
            id: old.id,
            name: "Zack AI",
            handle: taken ? expect.stringMatching(/^zack-ai-/) : "zack-ai",
          });
          expect(await agentIdFor(db, "zack-ki")).toBe(old.id);
          await connection.migrate();
          expect(
            await systemWrite(
              { db, now: new Date() },
              "meeting.process",
              async (ctx) => ctx.actor,
            ),
          ).toEqual(row);
          await expect(
            db.insert(actor).values({
              kind: "agent",
              name: "Zack KI",
              handle: "zack-ki-another",
            }),
          ).rejects.toThrow();
          expect(await db.select().from(actor).where(aiIdentity)).toEqual([
            row,
          ]);
        } finally {
          await connection.close();
        }
      }),
    60_000,
  );

  it(
    "upgrades 300 old tasks and numbers concurrent imports on different connections",
    () =>
      withDatabase(async (url) => {
        const client = postgres(url, { onnotice: () => {} });
        const connection = createDb(url);
        try {
          await migrate(drizzle(client), { migrationsFolder });
          await client`insert into actor (name, handle, role, kind) values ('Sam', 'sam', 'owner', 'human')`;
          await client`insert into project (name, slug, tier) values ('Home', 'home', 'produkt')`;
          await client`insert into task (project_id, creator_id, title, status, created_at)
            select p.id, a.id, 'Item ' || i, 'todo', now() - i * interval '1 second'
            from project p, actor a, generate_series(1,300) i`;
          await connection.migrate();
          expect(await client`select * from ours_task_number`).toHaveLength(0);
          await client`insert into ours_project_prefix (project_id, prefix) select id, 'HOME' from project`;
          const imported = (title: string) =>
            client.begin(async (tx) => {
              await tx`insert into task (project_id, creator_id, title, status)
              select p.id, a.id, ${title}, 'todo' from project p, actor a where a.handle = 'sam'`;
              const [row] =
                await tx`select pg_backend_pid() as pid, pg_sleep(0.05)`;
              return row.pid;
            });
          const [one, two] = await Promise.all([imported("A"), imported("B")]);
          expect(one).not.toBe(two);
          const rows =
            await client`select t.num, n.number from task t join ours_task_number n on n.task_id = t.id order by n.number`;
          expect(rows).toHaveLength(302);
          expect(rows[0]).toEqual({ num: 300, number: 1 });
          expect(rows[299]).toEqual({ num: 1, number: 300 });
          expect(rows.slice(300).map((r) => r.number)).toEqual([301, 302]);
        } finally {
          await client.end();
          await connection.close();
        }
      }),
    60_000,
  );

  it(
    "fills an empty database, and a second start changes nothing",
    () =>
      withDatabase(async (url) => {
        const connection = createDb(url);
        try {
          await connection.migrate();
          expect(await applied(connection.db)).toEqual(expected);
          await connection.migrate();
          expect(await applied(connection.db)).toEqual(expected);
        } finally {
          await connection.close();
        }
      }),
    60_000,
  );

  it(
    "adds ours to a database the author's version filled, and keeps its data",
    () =>
      withDatabase(async (url) => {
        const client = postgres(url, { max: 1, onnotice: () => {} });
        await migrate(drizzle(client), { migrationsFolder });
        await client`insert into "user" (id, name, email) values ('toni', 'Toni', 'toni@example.test')`;
        await client.end();
        const connection = createDb(url);
        try {
          await connection.migrate();
          expect(await applied(connection.db)).toEqual(expected);
          expect(
            resultRows(await connection.db.execute(sql`select id from "user"`)),
          ).toEqual([{ id: "toni" }]);
        } finally {
          await connection.close();
        }
      }),
    60_000,
  );
});
