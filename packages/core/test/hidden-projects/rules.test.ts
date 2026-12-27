import { and, eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { actAs, mayHear, readAs } from "../../src/acl/identity.ts";
import { installAcl, uninstallAcl } from "../../src/acl/install.ts";
import { everyoneId } from "../../src/db/schema-ours.ts";
import {
  callOp,
  getFile,
  type OpContext,
  schema as s,
} from "../../src/index.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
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
    `select relname as name from pg_class where relnamespace = 'public'::regnamespace and relkind = 'r' and has_table_privilege('zack_member', oid, 'select')`,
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
          // Another table still refers to a row Tom may delete, or the row
          // needs more than Edit.
          if (!["23503", "forbidden"].includes((error.cause ?? error).code))
            throw error;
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
        `insert into ours_group_project select id, '${w.management.project}', 'view' from ours_group where name = 'Team'`,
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
        `update ours_group_project set level = 'edit' where project_id = '${w.management.project}'`,
      ),
    );
    // These rights came by SQL, not by the call that follows.
    await tx.execute(sql`select set_config('zack.rights', '', true)`);
    await callOp(tom, "task.update", { id: task, title: "Changed" });
    await tx.execute(
      sql.raw(`delete from ours_group_member where actor_id = '${w.tom.id}'`),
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
      sql.raw(`insert into ours_agent_set values ('${agent.id}')`),
    );
    await tx.execute(
      sql.raw(
        `insert into ours_agent_project values ('${agent.id}', '${w.management.project}', 'edit')`,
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
    const page = await callOp({ ...w.ctx(w.tom), db: tx }, "doc.create", {
      slug: "page-quarzmond",
      title: "Mine",
    });
    expect(page.slug).toBe("page-quarzmond-2");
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
  const event = { ...task, op: "task.update" };
  expect(await mayHear(w.ctx(w.founder), event)).toBe(true);
  expect(await mayHear(w.ctx(w.tom), event)).toBe(false);
});

it("keeps the file of a page only as long as the page embeds it", async () => {
  await takenBack(async (tx) => {
    const [file] = await tx
      .insert(s.file)
      .values({
        name: "sketch.pdf",
        mime: "application/pdf",
        size: 1,
        data: Buffer.from("x"),
        createdBy: w.founder.id,
      })
      .returning();
    const page = w.regular.values.slug[1] as string;
    const reads = () =>
      readAs({ ...w.ctx(w.tom), db: tx }, (db) =>
        getFile({ ...w.ctx(w.tom), db }, file.id),
      ).then(() => "read", code);
    const write = (bodyMd: string) =>
      tx.update(s.doc).set({ bodyMd }).where(eq(s.doc.slug, page));
    expect(await reads()).toBe("not_found");
    await write(`![Sketch](/api/v1/files/${file.id})`);
    expect(await reads()).toBe("read");
    await write("Nothing");
    expect(await reads()).toBe("not_found");
    // What a start fills in for texts from before the rules.
    await write(`![Sketch](/api/v1/files/${file.id.toUpperCase()})`);
    await tx.execute(sql`delete from ours_file_ref`);
    await installAcl(tx);
    expect(await reads()).toBe("read");
  });
});

it("lets the nearest rule decide: a subproject's own replaces its parent's", async () => {
  await takenBack(async (tx) => {
    const run = (text: string) => tx.execute(sql.raw(text));
    const [child] = await tx
      .insert(s.project)
      .values({
        slug: "inner",
        name: "Inner",
        tier: "produkt",
        parentId: w.management.project,
      })
      .returning();
    const level = async (actor: typeof w.tom) =>
      rows<{ level: number }>(
        await run(
          `select level from acl.levels('${actor.id}') where project_id = '${child.id}'`,
        ),
      )[0].level;
    expect([await level(w.tom), await level(w.founder)]).toEqual([0, 3]);
    expect([await level(w.agentA), await level(w.agentB)]).toEqual([2, 0]);
    await run(
      `insert into ours_group_project select id, '${child.id}', 'view' from ours_group where name = 'Team'`,
    );
    expect([await level(w.tom), await level(w.founder)]).toEqual([1, 0]);
    expect(await level(w.boss)).toBe(3);
    // An agent's set may give a subproject less than its parent.
    await run(
      `delete from ours_group_project where project_id = '${child.id}'`,
    );
    await run(
      `insert into ours_agent_project values ('${w.agentA.id}', '${child.id}', 'view')`,
    );
    expect(await level(w.agentA)).toBe(1);
  });
});

it("keeps a deleted project closed, in its history and after an undo", async () => {
  await takenBack(async (tx) => {
    const as = (actor: typeof w.tom) => ({ ...w.ctx(actor), db: tx });
    await callOp(as(w.boss), "project.create", {
      slug: "onyx",
      name: "Onyxwort",
    });
    await callOp(as(w.boss), "project.create", {
      slug: "onyx-inner",
      name: "Onyxwort inner",
      parent: "onyx",
    });
    await tx.execute(
      sql`insert into ours_group_project select g.id, p.id, 'edit' from ours_group g, project p where g.name = 'Founders' and p.slug = 'onyx'`,
    );
    const seen = async (actor: typeof w.tom) =>
      rows<{ row: string }>(
        await actAs(as(actor), () =>
          tx.execute(sql`select e::text as row from event e`),
        ),
      ).filter(({ row }) => row.includes("Onyxwort")).length;
    expect(await seen(w.tom)).toBe(0);
    const { eventId } = (await callOp(as(w.boss), "project.delete", {
      slug: "onyx",
      content: "delete",
    })) as { eventId: string };
    expect(await seen(w.founder)).toBeGreaterThan(2);
    expect(await seen(w.tom)).toBe(0);
    expect(await seen(w.agentB)).toBe(0);
    await callOp(as(w.boss), "history.revert", { id: eventId });
    const lists = async (actor: typeof w.tom) =>
      JSON.stringify(await callOp(as(actor), "project.list", {})).includes(
        "Onyxwort",
      );
    expect(await lists(w.founder)).toBe(true);
    expect(await lists(w.tom)).toBe(false);
  });
});

it("covers a new table that refers to a task or a project at the next start", async () => {
  await takenBack(async (tx) => {
    await tx.execute(
      sql`create table later_thing (id uuid primary key default gen_random_uuid(), task_id uuid references task, words text)`,
    );
    await tx.execute(
      sql`insert into later_thing (task_id, words) select id, title from task`,
    );
    await installAcl(tx);
    const seen = async (actor: typeof w.tom) =>
      JSON.stringify(
        rows(
          await actAs({ ...w.ctx(actor), db: tx }, () =>
            tx.execute(sql`select words from later_thing`),
          ),
        ),
      );
    expect(await seen(w.tom)).toContain(w.regular.word);
    expect(await seen(w.tom)).not.toContain(w.management.word);
    expect(await seen(w.founder)).toContain(w.management.word);
  });
});

it("lets no limited caller read or change who may see what", async () => {
  for (const table of [
    "ours_group",
    "ours_group_member",
    "ours_group_project",
    "ours_agent_set",
    "ours_agent_project",
    "ours_token_limit",
    "ours_chore",
    "ours_chore_agent",
    "ours_chore_pick",
    "ours_chore_access",
    "ours_deleted_project",
    "ours_file_ref",
    "ours_line",
    "ours_line_agent",
    "ours_line_work",
    "ours_telegram_link",
    "ours_telegram_code",
  ])
    for (const text of [`select * from ${table}`, `delete from ${table}`])
      expect(
        await readAs(w.ctx(w.tom), (db) => db.execute(sql.raw(text))).then(
          () => `${text} worked`,
          code,
        ),
      ).toBe("forbidden");
});

it("refuses the emergency exit while a project is closed to anyone", async () => {
  await takenBack(async (tx) => {
    vi.stubEnv("ZACK_ACL", "off");
    try {
      await expect(uninstallAcl(tx)).rejects.toThrow("ZACK_ACL=off would open");
      await tx.execute(sql`delete from ours_group_project`);
      await expect(uninstallAcl(tx)).rejects.toThrow("ZACK_ACL=off would open");
      await tx.execute(sql`delete from ours_agent_set`);
      // No setting at all hides everything.
      await expect(uninstallAcl(tx)).rejects.toThrow("ZACK_ACL=off would open");
      await tx.execute(
        sql`insert into ours_group_project select ${everyoneId}, id, 'view' from project`,
      );
      await uninstallAcl(tx);
      await installAcl(tx);
      const tom = { ...w.ctx(w.tom), db: tx };
      const task = w.management.values.number[0] as number;
      await callOp(tom, "comment.add", { id: task, text: "Without rules" });
      expect((await callOp(tom, "task.get", { id: task })).title).toContain(
        w.management.word,
      );
    } finally {
      vi.unstubAllEnvs();
    }
  });
});

it("limits everyone but the workspace owner, and the owner's agents", async () => {
  await takenBack(async (tx) => {
    const limited = async (actor: typeof w.tom) =>
      rows<{ limited: boolean }>(
        await tx.execute(sql`select acl.enter(${actor.id}::uuid) as limited`),
      )[0].limited;
    const [aide] = await tx
      .insert(s.actor)
      .values({
        kind: "agent",
        handle: "aide",
        name: "Aide",
        ownerId: w.boss.id,
      })
      .returning();
    for (const actor of [w.boss, aide])
      expect(await limited(actor)).toBe(false);
    for (const actor of [w.founder, w.tom, w.agentA, w.agentB])
      expect(await limited(actor)).toBe(true);
    // With projects of its own the owner's agent has them, and Edit at most.
    await tx.execute(sql`insert into ours_agent_set values (${aide.id})`);
    expect(await limited(aide)).toBe(true);
  });
});

it("keeps a project made during a read out of that read", async () => {
  await takenBack(async (tx) => {
    const list = (reading: boolean) =>
      actAs({ ...w.ctx(w.tom), db: tx }, async () => {
        await tx.execute(sql`select set_config('role', 'none', true)`);
        await tx.execute(sql`select acl.enter(${w.tom.id}::uuid, ${reading})`);
        await tx.execute(
          sql`insert into project (slug, name, tier) values (${`late-${reading}`}, 'Late', 'produkt')`,
        );
        await tx.execute(
          sql`insert into task (title, project_id, creator_id, status) select 'Late task', id, ${w.boss.id}::uuid, 'todo' from project where slug = ${`late-${reading}`}`,
        );
        await tx.execute(sql`select set_config('role', 'zack_member', true)`);
        const found = rows<{ slug: string }>(
          await tx.execute(
            sql`select p.slug from project p left join task t on t.project_id = p.id where p.slug = ${`late-${reading}`}
              union all select title from task where title = 'Late task'`,
          ),
        );
        return found.length;
      });
    expect(await list(true)).toBe(0);
    // A write has the lock, so a new project there is its own.
    expect(await list(false)).toBe(2);
  });
});

it("covers history written before the rules existed", async () => {
  // An entry about a comment and its task, both deleted for good since.
  await w.query(
    `insert into event (at, via, op, entity, entity_id, changes, summary) values (now(), 'ui', 'comment.add', 'comment', gen_random_uuid(),
      jsonb_build_array(jsonb_build_object('entity', 'comment', 'after', jsonb_build_object('taskId', gen_random_uuid()))), 'Said verlorenwort')`,
  );
  // As the rows look before the first start: no stamp at all.
  await w.query(`alter table event disable trigger acl_refs`);
  await w.query(`update event set acl_refs = null, acl_projects = null`);
  await w.query(`alter table event enable trigger acl_refs`);
  const seen = (word: string, actor = w.tom) =>
    readAs(
      w.ctx(actor),
      async (db) =>
        rows<{ row: string }>(
          await db.execute(sql`select e::text as row from event e`),
        ).filter(({ row }) => row.includes(word)).length,
    );
  expect(await seen(w.regular.word)).toBe(0);
  await installAcl(w.database.db);
  expect(await seen(w.regular.word)).toBeGreaterThan(0);
  expect(await seen(w.management.word)).toBe(0);
  // Nobody can say whose this was: read by those from whom nothing is hidden.
  for (const actor of [w.boss, w.founder])
    expect(await seen("verlorenwort", actor)).toBe(1);
  for (const actor of [w.tom, w.agentA, w.agentB])
    expect(await seen("verlorenwort", actor)).toBe(0);
  await installAcl(w.database.db);
  expect(await seen("verlorenwort")).toBe(0);
});
