import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { readAs } from "../../src/acl/identity.ts";
import { callOp, type OpContext, schema as s } from "../../src/index.ts";
import * as w from "./world.ts";

/** Records in sight that point at hidden ones, and one's own functions. */
beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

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
const slug = "plan-kolibriwort";
const code = (error: unknown) => (error as { code?: string }).code;

it("lets an Admin of a subproject work under a parent out of sight", async () => {
  await takenBack(async (tx) => {
    await tx
      .update(s.project)
      .set({ parentId: w.management.project })
      .where(eq(s.project.id, w.regular.project));
    await tx.execute(
      sql`update ours_group_project r set level = 'admin' from ours_group g where g.id = r.group_id and g.name = 'Team'`,
    );
    await tx.execute(sql`select set_config('zack.rights', '', true)`);
    const tom = { ...w.ctx(w.tom), db: tx };
    const unseen = (answer: unknown) =>
      expect(JSON.stringify(answer)).not.toContain(w.management.project);
    unseen(await callOp(tom, "project.list", {}));
    unseen(await callOp(tom, "project.get", { slug }));
    unseen(await callOp(tom, "project.update", { slug, name: "Renamed" }));
    unseen(await callOp(tom, "project.archive", { slug }));
    unseen(await callOp(tom, "project.restore", { slug }));
    const history = await callOp(tom, "history.list", { project: slug });
    expect(JSON.stringify(history)).toContain("project.archive");
    unseen(history);
    // The history itself keeps the parent, so an undo is complete.
    const [row] = await tx
      .select()
      .from(s.project)
      .where(eq(s.project.slug, slug));
    expect([row.name, row.parentId]).toEqual(["Renamed", w.management.project]);
    const [event] = await tx
      .select()
      .from(s.event)
      .where(eq(s.event.op, "project.archive"));
    expect(JSON.stringify(event.changes)).toContain(w.management.project);
    // Nobody can put a project below one they have no Admin in.
    await callOp({ ...w.ctx(w.boss), db: tx }, "project.create", {
      slug: "loose",
      name: "Loose",
    });
    await callOp({ ...w.ctx(w.boss), db: tx }, "group.project", {
      group: "Team",
      project: "loose",
      level: "admin",
    });
    const [loose] = await tx
      .select()
      .from(s.project)
      .where(eq(s.project.slug, "loose"));
    expect(
      await tx
        .transaction((inner) =>
          readAs({ ...tom, db: inner }, (db) =>
            db
              .update(s.project)
              .set({ parentId: w.management.project })
              .where(eq(s.project.id, loose.id)),
          ),
        )
        .then(() => "done", code),
    ).toBe("forbidden");
    // Someone who sees the parent still gets it.
    expect(
      JSON.stringify(
        await callOp({ ...w.ctx(w.boss), db: tx }, "project.get", { slug }),
      ),
    ).toContain(w.management.project);
  });
});

it("gives no trace of the hidden parent in any read", async () => {
  await w.query(
    `update project set parent_id = '${w.management.project}' where id = '${w.regular.project}'`,
  );
  // And records of the open project that point at hidden ones.
  const first = async (table: string) =>
    (
      await w.query<{ id: string }>(
        `select id from ${table} where project_id = '${w.management.project}' limit 1`,
      )
    )[0].id;
  const [page, source] = [await first("doc"), await first("source")];
  await w.query(
    `update task set playbook_doc_id = '${page}', source_id = '${source}' where project_id = '${w.regular.project}'`,
  );
  await w.query(
    `update idea set source_id = '${source}', promoted_project_id = '${w.management.project}', promoted_slug = 'plan-quarzmond' where project_id = '${w.regular.project}'`,
  );
  const leaks: string[] = [];
  for (const op of w.reads)
    for (const input of w.inputs(op, w.regular)) {
      const text = await w.answer(w.tom, op.name, input);
      const found = w.trace(text, input, w.management);
      if (found) leaks.push(`${op.name} ${JSON.stringify(input)}: ${found}`);
      if (text.startsWith("CRASH") && !text.includes("grant service"))
        leaks.push(`${op.name} ${JSON.stringify(input)} ${text}`);
    }
  expect(leaks).toEqual([]);
}, 300_000);

it("lets a read call another read", async () => {
  const titles = await readAs(w.ctx(w.tom), (db) =>
    callOp({ ...w.ctx(w.tom), db }, "task.list", {}),
  );
  expect(JSON.stringify(titles)).toContain(w.regular.word);
  expect(JSON.stringify(titles)).not.toContain(w.management.word);
});

it("reads the rights from the real tables, not from someone's temporary ones", async () => {
  await takenBack(async (tx) => {
    const tom = { ...w.ctx(w.tom), db: tx };
    await readAs(tom, async (db) => {
      await db.execute(sql`create temp table project (id uuid)`);
      await db.execute(
        sql`create temp table ours_group_project (project_id uuid)`,
      );
    });
    const level = await tx.execute(
      sql`select level from acl.levels(${w.tom.id}::uuid) where project_id = ${w.management.project}::uuid`,
    );
    expect((level as unknown as { rows: unknown[] }).rows).toEqual([
      { level: 0 },
    ]);
  });
  const loose = await w.query(
    `select proname from pg_proc where pronamespace = 'acl'::regnamespace and prosecdef and not coalesce(proconfig, '{}') @> array['search_path=public, pg_temp']`,
  );
  expect(loose).toEqual([]);
});
