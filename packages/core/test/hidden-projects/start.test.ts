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
import { drizzle } from "drizzle-orm/postgres-js";
import { migrate } from "drizzle-orm/postgres-js/migrator";
import postgres from "postgres";
import { afterEach, describe, expect, it, vi } from "vitest";
import { readAs } from "../../src/acl/identity.ts";
import {
  createDb,
  type Db,
  migrationsFolder,
  resultRows,
} from "../../src/db/index.ts";
import { oursMigrations } from "../../src/db/ours.ts";
import { everyoneId } from "../../src/db/schema-ours.ts";
import { type Actor, callOp, schema as s } from "../../src/index.ts";

/** Starts on databases that lived without the rules, against a real server. */
const admin = process.env.ZACK_TEST_POSTGRES_URL;
const secret = "Quiet otter";

describe.skipIf(!admin)("a start on an existing database", () => {
  afterEach(() => vi.unstubAllEnvs());

  async function withDatabase(
    run: (url: URL, root: postgres.Sql) => Promise<void>,
  ) {
    const name = `zack_start_${randomBytes(6).toString("hex")}`;
    const root = postgres(admin as string, { max: 1, onnotice: () => {} });
    const url = new URL(admin as string);
    url.pathname = `/${name}`;
    try {
      await root.unsafe(`create database ${name}`);
      await run(url, root);
    } finally {
      await root.unsafe(`drop database if exists ${name} with (force)`);
      // The login one of the tests makes, named like its database.
      await root.unsafe(`drop role if exists ${name}`);
      await root.end();
    }
  }

  /** What the version before the rules does at its start. */
  async function startBefore(url: URL) {
    const folder = mkdtempSync(join(tmpdir(), "ours-before-"));
    const client = postgres(url.href, { max: 1, onnotice: () => {} });
    try {
      cpSync(oursMigrations(migrationsFolder).migrationsFolder, folder, {
        recursive: true,
      });
      const file = join(folder, "meta", "_journal.json");
      const journal = JSON.parse(readFileSync(file, "utf8"));
      const at = journal.entries.findIndex((entry: { tag: string }) =>
        entry.tag.endsWith("project_rights"),
      );
      expect(at).toBeGreaterThan(0);
      journal.entries = journal.entries.slice(0, at);
      writeFileSync(file, JSON.stringify(journal));
      expect(readdirSync(folder).length).toBeGreaterThan(1);
      await migrate(drizzle(client), { migrationsFolder });
      await migrate(drizzle(client), {
        ...oursMigrations(migrationsFolder),
        migrationsFolder: folder,
      });
    } finally {
      await client.end();
      rmSync(folder, { recursive: true });
    }
  }

  async function fill(db: Db) {
    const [boss, tom] = await db
      .insert(s.actor)
      .values([
        { kind: "human", role: "owner", handle: "boss", name: "Bo" },
        { kind: "human", role: "member", handle: "tom", name: "Tom" },
      ])
      .returning();
    const [project] = await db
      .insert(s.project)
      .values({ slug: "otter", name: secret, tier: "produkt" })
      .returning();
    const [task] = await db
      .insert(s.task)
      .values({
        title: secret,
        projectId: project.id,
        creatorId: boss.id,
        status: "todo",
      })
      .returning();
    await db.insert(s.event).values({
      at: new Date().toISOString(),
      actorId: boss.id,
      via: "ui",
      op: "task.create",
      entity: "task",
      entityId: task.id,
      changes: [{ entity: "task", id: task.id, before: null, after: task }],
      summary: secret,
    } as never);
    return { boss, tom, project };
  }

  const share = (project: string) =>
    sql`insert into ours_group_project values (${everyoneId}, ${project}, 'edit')`;

  /** Every row of the author's tables, without the stamps on the history. */
  async function content(db: Db) {
    const tables = resultRows<{ name: string }>(
      await db.execute(
        sql`select relname as name from pg_class where relnamespace = 'public'::regnamespace and relkind = 'r' and relname not like 'ours\\_%' order by 1`,
      ),
    );
    const all: Record<string, string> = {};
    for (const { name } of tables)
      all[name] = resultRows<{ row: string }>(
        await db.execute(
          sql.raw(
            `select coalesce(string_agg(x::text, '' order by x::text), '') as row from (select to_jsonb(t) - 'acl_refs' - 'acl_projects' as x from public."${name}" t) y`,
          ),
        ),
      )[0].row;
    return all;
  }

  const titles = async (db: Db, actor: Actor) =>
    JSON.stringify(
      await callOp({ db, actor, via: "ui", now: new Date() }, "task.list", {}),
    );
  const history = (db: Db, actor: Actor) =>
    readAs({ db, actor, via: "ui" }, async (tx) =>
      JSON.stringify(
        resultRows(await tx.execute(sql`select summary from event`)),
      ),
    );

  it(
    "starts twice with the same content, and the version before starts again",
    () =>
      withDatabase(async (url) => {
        await startBefore(url);
        const connection = createDb(url.href);
        const { db } = connection;
        try {
          const { boss, tom, project } = await fill(db);
          const before = await content(db);
          await connection.migrate();
          const first = await content(db);
          for (const name of ["actor", "project", "task", "event", "comment"])
            expect(first[name]).toBe(before[name]);
          await connection.migrate();
          expect(await content(db)).toEqual(first);
          // Hidden until somebody shares it.
          expect(await titles(db, tom)).not.toContain(secret);
          expect(await history(db, tom)).not.toContain(secret);
          expect(await titles(db, boss)).toContain(secret);
          await db.execute(share(project.id));
          expect(await titles(db, tom)).toContain(secret);
          expect(await history(db, tom)).toContain(secret);

          // Back to the version before, which writes on, and forward again.
          await startBefore(url);
          await db.insert(s.task).values({
            title: "Written before",
            projectId: project.id,
            creatorId: tom.id,
            status: "todo",
          });
          await connection.migrate();
          expect(await titles(db, tom)).toContain("Written before");
          await db.execute(sql`delete from ours_group_project`);
          expect(await titles(db, tom)).not.toContain(secret);
          expect(await titles(db, tom)).not.toContain("Written before");
          expect(await history(db, tom)).not.toContain(secret);

          // The emergency exit does not open it, and leaves the rules in place.
          vi.stubEnv("ZACK_ACL", "off");
          await expect(connection.migrate()).rejects.toThrow("ZACK_ACL=off");
          vi.unstubAllEnvs();
          expect(await titles(db, tom)).not.toContain(secret);
        } finally {
          await connection.close();
        }
      }),
    60_000,
  );

  it(
    "starts without rules that cannot be built, and gets the levels back",
    () =>
      withDatabase(async (url) => {
        const [open, restore] = [
          ...readFileSync(
            join(migrationsFolder, "../../../../../docs/OURS.md"),
            "utf8",
          ).matchAll(/^ *(begin; .* commit;)$/gm),
        ].map((match) => match[1]);
        const connection = createDb(url.href);
        const { db } = connection;
        const client = postgres(url.href, { max: 1, onnotice: () => {} });
        const kept = async () =>
          JSON.stringify([
            await client`select * from ours_group_project order by 1, 2`,
            await client`select * from ours_agent_set`,
            await client`select * from ours_agent_project order by 1, 2`,
          ]);
        try {
          await connection.migrate();
          const { boss, tom, project } = await fill(db);
          const [agent] = await db
            .insert(s.actor)
            .values({
              kind: "agent",
              handle: "aide",
              name: "Aide",
              ownerId: boss.id,
            })
            .returning();
          await client`insert into ours_agent_set values (${agent.id})`;
          await client`insert into ours_agent_project values (${agent.id}, ${project.id}, 'view')`;
          await client`insert into ours_group_project values (${everyoneId}, ${project.id}, 'none')`;
          // A closed project that goes while the rules are off, and a
          // subproject whose only group goes meanwhile.
          const [goes, child] = await db
            .insert(s.project)
            .values([
              { slug: "newt", name: "Newt", tier: "produkt" },
              {
                slug: "pup",
                name: "Pup",
                tier: "produkt",
                parentId: project.id,
              },
            ] as const)
            .returning();
          const [task] = await db
            .insert(s.task)
            .values({
              title: "Silent newt",
              projectId: goes.id,
              creatorId: boss.id,
              status: "todo",
            })
            .returning();
          await db.insert(s.event).values({
            at: new Date().toISOString(),
            actorId: boss.id,
            via: "ui",
            op: "task.create",
            entity: "task",
            entityId: task.id,
            changes: [
              { entity: "task", id: task.id, before: null, after: task },
            ],
            summary: "Silent newt",
          } as never);
          expect(await history(db, tom)).not.toContain("Silent newt");
          const before = await kept();
          const [pack] =
            await client`insert into ours_group (name) values ('Pack') returning id`;
          await client`insert into ours_group_project values (${pack.id}, ${child.id}, 'view')`;
          // Two tables that refer to each other: "circular keys".
          await client.unsafe(
            `create table one (id uuid primary key, project_id uuid references project(id));
             create table two (id uuid primary key, one_id uuid references one(id));
             alter table one add column two_id uuid references two(id)`,
          );
          await expect(connection.migrate()).rejects.toThrow();
          vi.stubEnv("ZACK_ACL", "off");
          await expect(connection.migrate()).rejects.toThrow("ZACK_ACL=off");
          await client.unsafe(open);
          await connection.migrate();
          expect(await titles(db, tom)).toContain(secret);
          await client`delete from task where project_id = ${goes.id}`;
          await client`delete from project where id = ${goes.id}`;
          await client`delete from ours_group where id = ${pack.id}`;
          await client.unsafe(`drop table one, two cascade`);
          await client.unsafe(restore);
          vi.unstubAllEnvs();
          await connection.migrate();
          expect(await history(db, tom)).not.toContain("Silent newt");
          expect([
            ...(await client`select id, parent_id from ours_deleted_project`),
          ]).toEqual([{ id: goes.id, parent_id: null }]);
          // It does not follow its parent now.
          const added =
            await client`delete from ours_group_project where project_id = ${child.id} returning group_id, level`;
          expect([...added]).toEqual([{ group_id: everyoneId, level: "none" }]);
          expect(await kept()).toBe(before);
          expect(await titles(db, tom)).not.toContain(secret);
        } finally {
          await client.end();
          await connection.close();
        }
      }),
    60_000,
  );

  it(
    "starts beside a busy server without a gap in the rules",
    () =>
      withDatabase(async (url) => {
        const live = createDb(url.href);
        const next = createDb(url.href);
        try {
          await live.migrate();
          const { boss, tom } = await fill(live.db);
          let busy = true;
          let calls = 0;
          const failed: string[] = [];
          const load = Array.from({ length: 8 }, async (_, index) => {
            while (busy) {
              const actor = index % 2 ? tom : boss;
              const ctx = { db: live.db, actor, via: "ui", now: new Date() };
              await (calls++ % 2
                ? callOp(ctx as never, "task.list", {})
                : callOp(ctx as never, "task.create", {
                    title: `Paper ${calls} ${randomBytes(6).toString("hex")}`,
                  })
              ).catch((error) => {
                failed.push(String(error.cause?.message ?? error.message));
              });
            }
          });
          try {
            for (let start = 0; start < 4; start++) await next.migrate();
          } finally {
            busy = false;
            await Promise.all(load);
          }
          expect(calls).toBeGreaterThan(50);
          expect(failed).toEqual([]);
          expect(await titles(live.db, tom)).not.toContain(secret);
        } finally {
          await live.close();
          await next.close();
        }
      }),
    60_000,
  );

  it(
    "says what an ordinary database login is missing",
    () =>
      withDatabase(async (url, root) => {
        const login = url.pathname.slice(1);
        await root.unsafe(`create role ${login} login password 'plain'`);
        await root.unsafe(`alter database ${login} owner to ${login}`);
        const plain = new URL(url.href);
        plain.username = login;
        plain.password = "plain";
        const connection = createDb(plain.href);
        const inside = postgres(url.href, { max: 1, onnotice: () => {} });
        try {
          const error = await connection.migrate().then(
            () => "",
            (reason: Error) => reason.message,
          );
          expect(error).toContain(`login "${login}" may not run`);
          expect(error).toContain("alter function lower(text) leakproof");
          expect(error).toContain("ZACK_ACL=off");

          vi.stubEnv("ZACK_ACL", "off");
          await connection.migrate();
          const { tom, project } = await fill(connection.db);
          expect(await titles(connection.db, tom)).toContain(secret);
          vi.unstubAllEnvs();

          // The printed statements are all a superuser has to run.
          await inside.unsafe(error.slice(error.indexOf("\n") + 1));
          await connection.migrate();
          await connection.db.execute(share(project.id));
          expect(await titles(connection.db, tom)).toContain(secret);
          await connection.db.execute(sql`delete from ours_group_project`);
          expect(await titles(connection.db, tom)).not.toContain(secret);
        } finally {
          await connection.close();
          await inside.end();
        }
      }),
    60_000,
  );
});
