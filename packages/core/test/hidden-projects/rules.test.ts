import { and, eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { actAs, mayHear, readAs } from "../../src/acl/identity.ts";
import { installAcl } from "../../src/acl/install.ts";
import {
  callOp,
  getFile,
  type OpContext,
  schema as s,
} from "../../src/index.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 120_000);
afterAll(() => w.database.close());

const rows = <T>(result: unknown) => (result as { rows: T[] }).rows;
const undo = new Error("take back");
const takenBack = (run: (tx: OpContext["db"]) => Promise<void>) =>
  w.database.db
    .transaction(async (tx) => {
      await run(tx);
      throw undo;
    })
    .catch((error) => {
      if (error !== undo) throw error;
    });
const code = (error: unknown) => (error as { code?: string }).code;

it("keeps every table closed to plain SQL, whatever an operation asks", async () => {
  const tables = await w.query<{ name: string }>(
    `select relname as name from pg_class where relnamespace = 'public'::regnamespace and relkind = 'r'`,
  );
  const leaks: string[] = [];
  const open: string[] = [];
  for (const { name } of tables) {
    const found = async (actor: typeof w.tom) =>
      readAs(
        w.ctx(actor),
        async (db) =>
          rows<{ row: string }>(
            await db.execute(
              sql.raw(`select t::text as row from public."${name}" t`),
            ),
          ).filter(({ row }) => row.includes(w.management.word)).length,
      );
    for (const actor of [w.tom, w.agentB])
      if (await found(actor)) leaks.push(`${actor.handle} reads ${name}`);
    if (await found(w.founder)) open.push(name);
  }
  expect(open.length).toBeGreaterThan(30);
  expect(leaks).toEqual([]);
});

it("lets plain SQL change nothing out of sight", async () => {
  const tables = await w.query<{ name: string; key: string }>(
    `select c.relname as name, a.attname as key from pg_policies p join pg_class c on c.relname = p.tablename
     join pg_index i on i.indrelid = c.oid and i.indisprimary
     join pg_attribute a on a.attrelid = c.oid and a.attnum = i.indkey[0]
     where p.policyname = 'acl_update' and c.relname <> 'event'`,
  );
  expect(tables.length).toBeGreaterThan(40);
  const changed: string[] = [];
  for (const { name, key } of tables)
    for (const command of [
      `update public."${name}" set "${key}" = "${key}" returning *`,
      `delete from public."${name}" returning *`,
    ])
      await takenBack(async (tx) => {
        const touched = await actAs({ ...w.ctx(w.tom), db: tx }, async () =>
          rows<Record<string, unknown>>(await tx.execute(sql.raw(command))),
        ).catch((error) => {
          // Another table still refers to a row Tom may delete.
          if ((error.cause ?? error).code !== "23503") throw error;
          return [];
        });
        if (JSON.stringify(touched).includes(w.management.word))
          changed.push(command);
      });
  expect(changed).toEqual([]);
}, 60_000);

it("tells view from edit", async () => {
  await takenBack(async (tx) => {
    const tom = { ...w.ctx(w.tom), db: tx };
    const task = w.management.values.number[0] as number;
    await tx.execute(
      sql.raw(
        `insert into acl.team_project select id, '${w.management.project}', 'view' from acl.team where name = 'Team'`,
      ),
    );
    expect((await callOp(tom, "task.get", { id: task })).title).toContain(
      w.management.word,
    );
    const attempts: (() => Promise<unknown>)[] = [
      () => callOp(tom, "task.update", { id: task, title: "Changed" }),
      () =>
        callOp(tom, "task.update", { id: task, project: "plan-kolibriwort" }),
      () => callOp(tom, "comment.add", { id: task, text: "Hello" }),
      () =>
        callOp(tom, "task.create", { title: "New", project: "plan-quarzmond" }),
    ];
    for (const attempt of attempts)
      expect(
        await tx.transaction(() => attempt()).then(() => "done", code),
      ).toBe("forbidden");
    // The next call after the group gets more, or nothing, already knows.
    await tx.execute(
      sql.raw(
        `update acl.team_project set level = 'edit' where project_id = '${w.management.project}'`,
      ),
    );
    await callOp(tom, "task.update", { id: task, title: "Changed" });
    await tx.execute(
      sql.raw(`delete from acl.team_member where actor_id = '${w.tom.id}'`),
    );
    expect(
      await callOp(tom, "task.get", { id: task }).then(() => "read", code),
    ).toBe("not_found");
  });
});

it("never gives an agent more than its person", async () => {
  await takenBack(async (tx) => {
    const [agent] = await tx
      .insert(s.actor)
      .values({
        kind: "agent",
        handle: "toms",
        name: "Toms",
        ownerId: w.tom.id,
      })
      .returning();
    await tx.execute(
      sql.raw(`insert into acl.agent_set values ('${agent.id}')`),
    );
    await tx.execute(
      sql.raw(
        `insert into acl.agent_project values ('${agent.id}', '${w.management.project}', 'edit')`,
      ),
    );
    const projects = await callOp(
      { ...w.ctx(agent), db: tx },
      "project.list",
      {},
    );
    expect(projects).toEqual([]);
  });
});

it("lets an agent with its own set create nothing outside it", async () => {
  await takenBack(async (tx) => {
    const agent = { ...w.ctx(w.agentB), db: tx };
    const attempt = (run: () => Promise<unknown>) =>
      tx.transaction(() => run()).then(() => "done", code);
    expect(
      await attempt(() => callOp(agent, "task.create", { title: "Anywhere" })),
    ).toBe("forbidden");
    expect(
      await attempt(() => callOp(agent, "project.create", { name: "Mine" })),
    ).toBe("forbidden");
    expect(
      await attempt(() =>
        callOp(agent, "task.create", {
          title: "Inside",
          project: "plan-kolibriwort",
        }),
      ),
    ).toBe("done");
  });
});

it("does not say who holds a taken address", async () => {
  await takenBack(async (tx) => {
    const error = await tx
      .transaction(() =>
        callOp({ ...w.ctx(w.tom), db: tx }, "doc.create", {
          slug: "page-quarzmond",
          title: "Mine",
        }),
      )
      .then(
        () => undefined,
        (error: Error) => error.message,
      );
    expect(error).toBe("A record already uses that identifier.");
  });
});

it("follows a task that moves into the hidden project, with its history", async () => {
  await takenBack(async (tx) => {
    const task = w.regular.values.number[0] as number;
    const tom = { ...w.ctx(w.tom), db: tx };
    expect(
      (await callOp(tom, "history.list", { task })).length,
    ).toBeGreaterThan(0);
    await callOp({ ...w.ctx(w.boss), db: tx }, "task.update", {
      id: task,
      project: "plan-quarzmond",
    });
    const left = await actAs(tom, () =>
      tx
        .select()
        .from(s.event)
        .innerJoin(
          s.task,
          and(eq(s.task.id, s.event.entityId), eq(s.task.num, task)),
        ),
    );
    expect(left).toEqual([]);
    const text = rows<{ row: string }>(
      await actAs(tom, () =>
        tx.execute(sql`select e::text as row from event e`),
      ),
    );
    expect(
      text.filter(({ row }) => row.includes("Prepare the figures kolibriwort")),
    ).toEqual([]);
  });
});

it("hides files and live updates of the hidden project", async () => {
  const [file] = await w.database.db
    .insert(s.file)
    .values({
      name: "plan.pdf",
      mime: "application/pdf",
      size: 1,
      data: Buffer.from("x"),
      createdBy: w.founder.id,
    })
    .returning();
  await callOp(w.ctx(w.founder), "comment.add", {
    id: w.management.values.number[0] as number,
    text: `See /api/v1/files/${file.id}`,
  });
  const open = (actor: typeof w.tom) =>
    readAs(w.ctx(actor), (db) =>
      getFile({ ...w.ctx(actor), db }, file.id),
    ).then(() => "read", code);
  expect(await open(w.founder)).toBe("read");
  expect(await open(w.agentA)).toBe("read");
  expect(await open(w.tom)).toBe("not_found");
  expect(await open(w.agentB)).toBe("not_found");
  const [task] = await w.query<{ id: string }>(
    `select id from task where project_id = '${w.management.project}'`,
  );
  expect(await mayHear(w.ctx(w.founder), task)).toBe(true);
  expect(await mayHear(w.ctx(w.tom), task)).toBe(false);
});

it("covers history written before the rules existed", async () => {
  await w.query(`update event set acl_projects = null`);
  const seen = (word: string) =>
    readAs(
      w.ctx(w.tom),
      async (db) =>
        rows<{ row: string }>(
          await db.execute(sql`select e::text as row from event e`),
        ).filter(({ row }) => row.includes(word)).length,
    );
  expect(await seen(w.regular.word)).toBe(0);
  await installAcl(w.database.db);
  expect(await seen(w.regular.word)).toBeGreaterThan(0);
  expect(await seen(w.management.word)).toBe(0);
});
