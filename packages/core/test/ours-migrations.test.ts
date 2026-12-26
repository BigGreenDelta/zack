import { randomBytes } from "node:crypto";
import {
  cpSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { sql } from "drizzle-orm";
import { readMigrationFiles } from "drizzle-orm/migrator";
import { drizzle } from "drizzle-orm/postgres-js";
import { migrate } from "drizzle-orm/postgres-js/migrator";
import postgres from "postgres";
import { describe, expect, it } from "vitest";
import {
  createDb,
  type Db,
  migrationsFolder,
  resultRows,
} from "../src/db/index.ts";
import { oursMigrations } from "../src/db/ours.ts";
import { createTestDb } from "../src/db/testing.ts";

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

  it.each([
    { from: "0009", extra: [] },
    { from: "0010", extra: [10] },
    { from: "0009 and 0011 without 0010", extra: [11] },
  ])(
    "keeps comments and drafts from $from on two starts",
    ({ extra }) =>
      withDatabase(async (url) => {
        const folder = mkdtempSync(join(tmpdir(), "ours-before-"));
        const client = postgres(url, { max: 1, onnotice: () => {} });
        const connection = createDb(url);
        try {
          cpSync(ours.migrationsFolder, folder, { recursive: true });
          const file = join(folder, "meta", "_journal.json");
          const journal = JSON.parse(readFileSync(file, "utf8"));
          journal.entries = entries(folder).filter(
            ({ idx }) => idx <= 9 || extra.includes(idx),
          );
          writeFileSync(file, JSON.stringify(journal));
          await migrate(drizzle(client), { migrationsFolder });
          await migrate(drizzle(client), { ...ours, migrationsFolder: folder });
          const [author] = await client`insert into actor (kind, handle, name)
            values ('human', 'toni', 'Toni') returning id`;
          const [task] =
            await client`insert into task (title, creator_id, status)
            values ('Meeting', ${author.id}, 'todo') returning id`;
          const [idea] = await client`insert into idea (title, creator_id)
            values ('Trip', ${author.id}) returning id`;
          await client`insert into comment (task_id, author_id, body)
            values (${task.id}, ${author.id}, 'Monday')`;
          await client`insert into idea_comment (idea_id, author_id, body)
            values (${idea.id}, ${author.id}, 'Train')`;
          await client`insert into ours_text_draft
            (kind, task_id, text, base, since, changed_at, contributors)
            values ('task', ${task.id}, 'Notes', '', now(), now(), '{}')`;
          if (extra.includes(10))
            await client`update comment set edited_at = '2025-01-01T00:00:00Z'`;
          if (extra.includes(11))
            await client`update ours_text_draft set help_until =
              jsonb_build_object(${author.id}::text, '2025-01-02T00:00:00Z')`;

          await connection.migrate();
          await connection.migrate();
          expect(
            await client`select hash, created_at::text as stamp
              from drizzle.__drizzle_migrations_ours order by created_at`,
          ).toEqual(
            readMigrationFiles(ours).map(({ hash, folderMillis }) => ({
              hash,
              stamp: String(folderMillis),
            })),
          );
          expect(
            await client`select body, edited_at = '2025-01-01T00:00:00Z' as edited from comment`,
          ).toEqual([
            {
              body: "Monday",
              edited: extra.includes(10) ? true : null,
            },
          ]);
          expect(
            await client`select body, edited_at from idea_comment`,
          ).toEqual([{ body: "Train", edited_at: null }]);
          expect(
            await client`select text, help_until from ours_text_draft`,
          ).toEqual([
            {
              text: "Notes",
              help_until: extra.includes(11)
                ? { [author.id]: "2025-01-02T00:00:00Z" }
                : {},
            },
          ]);
        } finally {
          await connection.close();
          await client.end();
          rmSync(folder, { recursive: true });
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
