import { randomUUID } from "node:crypto";
import { sql } from "drizzle-orm";
import postgres from "postgres";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { actAs, readAs } from "../../src/acl/identity.ts";
import { createDb, resultRows } from "../../src/db/index.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  schema as s,
} from "../../src/index.ts";

/** Many people on few connections, against a real server. */
const url = process.env.ZACK_TEST_POSTGRES_URL;
describe.skipIf(!url)("identity on shared connections", () => {
  const name = `zack_pool_${randomUUID().replaceAll("-", "")}`;
  const admin = url ? postgres(url, { max: 1 }) : undefined;
  let connection: ReturnType<typeof createDb>;
  let boss: Actor;
  let people: Actor[];
  const ctx = (actor: Actor): OpContext => ({
    db: connection.db,
    actor,
    via: "ui",
    now: new Date(),
  });

  beforeAll(async () => {
    await admin?.unsafe(`create database ${name}`);
    const target = new URL(url as string);
    target.pathname = `/${name}`;
    connection = createDb(target.href);
    await connection.migrate();
    const [first, ...rest] = await connection.db
      .insert(s.actor)
      .values(
        ["boss", "ada", "ben", "cleo"].map((handle, index) => ({
          kind: "human" as const,
          role: index ? ("member" as const) : ("owner" as const),
          handle,
          name: handle,
        })),
      )
      .returning();
    boss = first;
    people = rest;
    for (const person of people) {
      await callOp(ctx(boss), "project.create", {
        slug: `room-${person.handle}`,
        name: `Room ${person.handle}`,
      });
      await callOp(ctx(boss), "task.create", {
        title: `Secret of ${person.handle}`,
        project: `room-${person.handle}`,
        status: "todo",
      });
      await connection.db.execute(sql`with t as (insert into ours_group (name) values (${person.handle}) returning id),
        m as (insert into ours_group_member select id, ${person.id}::uuid from t)
        insert into ours_group_project select t.id, p.id, 'edit' from t, project p where p.slug = ${`room-${person.handle}`}`);
    }
  }, 60_000);
  afterAll(async () => {
    await connection?.close();
    await admin?.unsafe(`drop database ${name} with (force)`);
    await admin?.end();
  });

  it("shows each person only their own room, also between failures", async () => {
    const wrong: string[] = [];
    let failures = 0;
    const one = async (index: number) => {
      const person = people[index % people.length];
      const own = `Secret of ${person.handle}`;
      const kind = index % 7;
      if (kind === 3 || kind === 5) {
        // A statement that fails inside a read, and inside a write.
        const run =
          kind === 3
            ? readAs(ctx(person), (db) => db.execute(sql`select 1 / 0`))
            : connection.db.transaction((tx) =>
                actAs({ ...ctx(person), db: tx }, () =>
                  tx.execute(sql`insert into task (title) values (null)`),
                ),
              );
        await run.then(
          () => wrong.push("no failure"),
          () => failures++,
        );
        return;
      }
      if (kind === 6) {
        // The connection dies in the middle of a read.
        await readAs(ctx(person), (db) =>
          db.execute(sql`select pg_terminate_backend(pg_backend_pid())`),
        ).then(
          () => wrong.push("no failure"),
          () => failures++,
        );
        return;
      }
      const titles =
        kind === 4
          ? ((await callOp(ctx(person), "search", {
              query: "Secret",
            })) as unknown)
          : await callOp(ctx(person), "task.list", {});
      const text = JSON.stringify(titles);
      if (!text.includes(own)) wrong.push(`${person.handle} misses their own`);
      for (const other of people)
        if (other !== person && text.includes(`Secret of ${other.handle}`))
          wrong.push(`${person.handle} sees ${other.handle}`);
    };
    for (let round = 0; round < 10; round++)
      await Promise.all(
        Array.from({ length: 70 }, (_, index) => one(index + round)),
      );
    expect(wrong).toEqual([]);
    expect(failures).toBeGreaterThan(200);
  }, 60_000);

  it("gives every connection back without a person on it", async () => {
    const left = await Promise.all(
      Array.from({ length: 60 }, () =>
        connection.db.execute(
          sql`select current_user = session_user as clean, coalesce(current_setting('zack.actor', true), '') as actor, coalesce(current_setting('zack.hidden', true), '') as hidden, pg_backend_pid() as pid, pg_sleep(0.02)`,
        ),
      ),
    );
    const seen = left.flatMap((result) =>
      resultRows<{
        clean: boolean;
        actor: string;
        hidden: string;
        pid: number;
      }>(result),
    );
    expect(new Set(seen.map((row) => row.pid)).size).toBeGreaterThan(5);
    expect(seen.filter((row) => !row.clean || row.actor || row.hidden)).toEqual(
      [],
    );
  });

  it("holds a changed level from the moment the change is done", async () => {
    const [ada, ben] = people;
    const level = (level: "none" | "view" | "edit" | "admin") =>
      callOp(ctx(boss), "group.project", {
        group: "ben",
        project: "room-ada",
        level,
      });
    const order = { none: 0, view: 1, edit: 2, admin: 3 };
    // Each change with the time its call began and the time it was done.
    const changes = [{ from: 0, at: 0, level: 0 }];
    const between = (start: number, end: number) => {
      const possible = changes.filter(
        ({ from }, index) =>
          from <= end &&
          (index === changes.length - 1 || changes[index + 1].at >= start),
      );
      return Math.max(...possible.map((change) => change.level));
    };
    const tried: { need: number; start: number; end: number; what: string }[] =
      [];
    let busy = true;
    const work = [
      [1, () => callOp(ctx(ben), "project.get", { slug: "room-ada" })],
      [
        2,
        () =>
          callOp(ctx(ben), "task.create", {
            title: `Paper ${randomUUID()}`,
            project: "room-ada",
          }),
      ],
      [
        3,
        () =>
          callOp(ctx(ben), "project.update", {
            slug: "room-ada",
            note: randomUUID(),
          }),
      ],
    ] as const;
    const load = Array.from({ length: 9 }, async (_, index) => {
      const [need, run] = work[index % work.length];
      while (busy) {
        const start = performance.now();
        const done = await run().then(
          () => true,
          (error) => {
            if (!["forbidden", "not_found"].includes(error.code)) throw error;
            return false;
          },
        );
        if (done)
          tried.push({
            need,
            start,
            end: performance.now(),
            what: String(index),
          });
        await new Promise((resolve) => setTimeout(resolve, 2));
      }
    });
    for (let round = 0; round < 12; round++)
      for (const next of ["view", "admin", "none", "edit"] as const) {
        const from = performance.now();
        await level(next);
        changes.push({ from, at: performance.now(), level: order[next] });
        await new Promise((resolve) => setTimeout(resolve, 15));
      }
    busy = false;
    await Promise.all(load);
    expect(
      tried.filter(({ need, start, end }) => between(start, end) < need),
    ).toEqual([]);
    for (const need of [1, 2, 3])
      expect(tried.filter((item) => item.need === need).length).toBeGreaterThan(
        5,
      );
    await level("none");
    expect(ada.handle).toBe("ada");
  }, 60_000);

  it("refuses a deletion that would open an idea, and its preview", async () => {
    const [ada] = people;
    await callOp(ctx(ada), "idea.create", {
      title: "Secret plan",
      summary: "Only for this room.",
      project: "room-ada",
      owner: "ada",
    } as never);
    for (const dryRun of [true, false])
      await expect(
        callOp(ctx(boss), "project.delete", {
          slug: "room-ada",
          content: "delete",
          dryRun,
        }),
      ).rejects.toThrow("would open content of a closed project");
  });

  it("answers nothing to the limited role without a person", async () => {
    const outcome = await connection.db
      .transaction(async (tx) => {
        await tx.execute(sql`set local role zack_member`);
        return tx.execute(sql`select title from task`);
      })
      .then(
        () => "rows",
        () => "refused",
      );
    expect(outcome).toBe("refused");
  });
});
