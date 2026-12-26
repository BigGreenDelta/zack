import { sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { actAs } from "../../src/acl/identity.ts";
import { installAcl } from "../../src/acl/install.ts";
import { everyoneId } from "../../src/db/schema-ours.ts";
import { callOp, type OpContext, OpError } from "../../src/index.ts";
import * as w from "./world.ts";

/** What outlives a closed project or asset stays closed: see keepClosed. */
beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

type Tx = OpContext["db"];
const rows = <T>(result: unknown) => (result as { rows: T[] }).rows;
const undo = new Error("take back");
const takenBack = (run: (tx: Tx) => Promise<void>) =>
  w.database.db
    .transaction(async (tx) => {
      await run(tx);
      throw undo;
    })
    .catch((error) => {
      if (error !== undo) throw error;
    });
const as = (tx: Tx, actor: typeof w.tom) => ({ ...w.ctx(actor), db: tx });
/** A refused call is rolled back, as it is on its own connection. */
const refusal = (tx: Tx, run: (tx: Tx) => Promise<unknown>) =>
  tx
    .transaction((inner) => run(inner))
    .then(
      () => undefined,
      (error) => {
        if (!(error instanceof OpError)) throw error;
        return error;
      },
    );

/** Every table that still shows the word to someone outside. */
async function traces(tx: Tx, word: string, actors = [w.tom, w.agentB]) {
  const tables = rows<{ name: string }>(
    await tx.execute(
      sql`select relname as name from pg_class where relnamespace = 'public'::regnamespace and relkind = 'r' and has_table_privilege('zack_member', oid, 'select')`,
    ),
  );
  const found: string[] = [];
  for (const actor of actors)
    for (const { name } of tables) {
      const [row] = rows<{ count: number }>(
        await actAs(as(tx, actor), () =>
          tx.execute(
            sql.raw(
              `select count(*)::int as count from public."${name}" t where t::text ilike '%${word}%'`,
            ),
          ),
        ),
      );
      if (row.count) found.push(`${actor.handle} ${name}`);
    }
  return found;
}

async function room(tx: Tx, slug: string, closed = true) {
  const boss = as(tx, w.boss);
  const founder = as(tx, w.founder);
  await callOp(boss, "project.create", { slug, name: `Onyxwort ${slug}` });
  await tx.execute(
    sql`insert into ours_group_project select g.id, p.id, 'edit' from ours_group g, project p where g.name = 'Founders' and p.slug = ${slug}`,
  );
  if (!closed)
    await tx.execute(
      sql`insert into ours_group_project select ${everyoneId}, id, 'view' from project where slug = ${slug}`,
    );
  // These rights are the state before the test, not part of its writes.
  await tx.execute(sql`select set_config('zack.rights', '', true)`);
  const asset = (await callOp(founder, "asset.create", {
    title: "Onyxwort asset",
    kind: "produkt",
    status: "aktiv",
    project: slug,
  })) as { id: string };
  const idea = (await callOp(founder, "idea.create", {
    title: "Onyxwort idea",
    summary: "Onyxwort summary",
    project: slug,
    owner: w.founder.handle,
  })) as { num: number };
  await callOp(founder, "assumption.add", {
    idea: idea.num,
    statement: "Onyxwort they pay",
    kind: "zahlen",
  });
  const win = (of: string) =>
    callOp(founder, "win.add", { sentence: "Onyxwort win", of }) as Promise<{
      id: string;
    }>;
  return {
    asset,
    idea,
    wins: [await win(`asset:${asset.id}`), await win(`project:${slug}`)],
  };
}

it("refuses to delete a closed project whose ideas, assets and wins would open", async () => {
  await takenBack(async (tx) => {
    const { idea, wins } = await room(tx, "onyx");
    expect(await traces(tx, "onyxwort")).toEqual([]);
    const input = { slug: "onyx", content: "delete" as const };
    for (const dryRun of [true, false]) {
      const error = await refusal(tx, (db) =>
        callOp(as(db, w.boss), "project.delete", { ...input, dryRun }),
      );
      expect(error?.code).toBe("conflict");
      expect(error?.message).toContain("would open content of a closed");
      expect(error?.message).toContain(`1 ideas (I-${idea.num})`);
      expect(error?.message).toContain("1 assets (Onyxwort asset)");
      expect(error?.message).toContain(wins[1].id);
    }
    // The two ways the sentence names.
    await callOp(as(tx, w.boss), "project.create", {
      slug: "onyx-new",
      name: "Onyxwort new",
    });
    await tx.execute(
      sql`insert into ours_group_project select g.id, p.id, 'edit' from ours_group g, project p where g.name = 'Founders' and p.slug = 'onyx-new'`,
    );
    await callOp(as(tx, w.boss), "project.delete", {
      slug: "onyx",
      content: "move",
      target: "onyx-new",
    });
    expect(await traces(tx, "onyxwort")).toEqual([]);
  });
});

it("refuses to delete a closed asset while a win tells about it", async () => {
  await takenBack(async (tx) => {
    const { asset, wins } = await room(tx, "onyx");
    const founder = as(tx, w.founder);
    await callOp(founder, "asset.archive", { id: asset.id });
    const remove = (db: Tx, dryRun: boolean) =>
      callOp(as(db, w.founder), "asset.delete", { id: asset.id, dryRun });
    for (const dryRun of [true, false]) {
      const error = await refusal(tx, (db) => remove(db, dryRun));
      expect(error?.message).toContain(`1 wins (${wins[0].id})`);
    }
    await callOp(founder, "win.update", {
      id: wins[0].id,
      of: "project:onyx",
    });
    await remove(tx, false);
    expect(await traces(tx, "onyxwort")).toEqual([]);
  });
});

it("leaves the deletion of open projects and assets as it was", async () => {
  await takenBack(async (tx) => {
    const { asset } = await room(tx, "open", false);
    await callOp(as(tx, w.founder), "asset.archive", { id: asset.id });
    await callOp(as(tx, w.founder), "asset.delete", { id: asset.id });
    await callOp(as(tx, w.boss), "project.delete", {
      slug: "open",
      content: "delete",
    });
    expect(await traces(tx, "onyxwort")).toContain("tom idea");
  });
});

it("keeps a subproject closed that its parent closed", async () => {
  await takenBack(async (tx) => {
    const boss = as(tx, w.boss);
    await room(tx, "onyx");
    await callOp(boss, "project.create", {
      slug: "onyx-inner",
      name: "Onyxwort inner",
      parent: "onyx",
    });
    const attached = await tx.execute(sql`select acl.attached() as before`);
    const [{ before }] = rows<{ before: unknown }>(attached);
    await tx.execute(
      sql`update project set parent_id = null where slug = 'onyx-inner'`,
    );
    const open = async () =>
      rows<{ kind: string; ref: string }>(
        await tx.execute(
          sql`select kind, ref from jsonb_to_recordset(acl.detached(${JSON.stringify(before)}::text::jsonb)) as x(kind text, ref text)`,
        ),
      );
    // Moved out while the parent exists: a choice, not a deletion.
    expect(await open()).toEqual([]);
    await tx.execute(sql`delete from win`);
    await tx.execute(sql`update asset set project_id = null`);
    await tx.execute(sql`update idea set project_id = null`);
    await tx.execute(sql`delete from project where slug = 'onyx'`);
    // The subproject has no setting now, which hides it; the rest lies open.
    expect((await open()).map(({ kind }) => kind)).toEqual(["asset", "idea"]);
  });
});

// The author's next table is not in any list here or in the rules.
it("finds a new table whose rows a deletion only detaches", async () => {
  await takenBack(async (tx) => {
    await tx.execute(
      sql`create table later_thing (id uuid primary key default gen_random_uuid(), project_id uuid references project on delete set null, words text)`,
    );
    await callOp(as(tx, w.boss), "project.create", {
      slug: "onyx",
      name: "Onyxwort",
    });
    await tx.execute(
      sql`insert into ours_group_project select g.id, p.id, 'edit' from ours_group g, project p where g.name = 'Founders' and p.slug = 'onyx'`,
    );
    await tx.execute(
      sql`insert into later_thing (project_id, words) select id, 'Onyxwort' from project where slug = 'onyx'`,
    );
    await installAcl(tx);
    const remove = (db: Tx) =>
      callOp(as(db, w.boss), "project.delete", { slug: "onyx" });
    expect((await refusal(tx, remove))?.message).toContain("1 later_thing (");
    await tx.execute(sql`delete from later_thing`);
    await remove(tx);
    expect(await traces(tx, "onyxwort")).toEqual([]);
  });
});

/** Rows that may outlive what they point at (`personal` and `derived` in
 * install.ts): one person's bookkeeping, and what only repeats a text that
 * stays readable where it is. Think twice before adding the author's table. */
const accepted = new Set([
  "agent_signal",
  "ai_usage",
  "doc_link",
  "harness_session",
  "inbox_item",
  "meeting_proposal",
  "relay_message",
  "session_subject",
  "session_wake",
  "time_favourite",
]);

// The world has one row in every table that follows a project, also in the
// author's new ones. For each table others refer to: its closed rows go, and
// every key that can be cleared is. What opens must be named by the refusal.
it("names every row that would open, whichever table is deleted from", async () => {
  // A draft must have exactly one target. Track its mandatory cascade even
  // when this simulation disables triggers and drops the one-target check.
  const all = await w.query<{
    from: string;
    column: string;
    to: string;
    required: boolean;
  }>(
    `select c.relname as "from", a.attname as "column", t.relname as "to",
            a.attnotnull or (c.relname = 'ours_text_draft' and k.confdeltype = 'c') as required
     from pg_constraint k join pg_class c on c.oid = k.conrelid join pg_class t on t.oid = k.confrelid
     join pg_attribute a on a.attrelid = c.oid and a.attnum = k.conkey[1]
     where k.contype = 'f' and to_regprocedure('acl.below_' || t.relname || '(integer)') is not null
       and c.relnamespace = 'public'::regnamespace and (c.relname not like 'ours%' or c.relname = 'ours_text_draft') and c.relname <> 'event'
     union all select 'win', 'of_ref', t, false from unnest('{project,idea,asset}'::text[]) t`,
  );
  const keys = all.filter(({ required }) => !required);
  const missed: string[] = [];
  const named = new Set<string>();
  for (const target of new Set(keys.map(({ to }) => to)))
    await takenBack(async (tx) => {
      const run = async <T>(text: string) =>
        rows<T>(await tx.execute(sql.raw(text)));
      const [{ before }] = await run<{ before: unknown }>(
        `select acl.attached() as before`,
      );
      await run(`alter table project enable always trigger acl_deleted`);
      // A row that may not lose this key is deleted instead: no matter here.
      await run(
        `do $$ declare k record; begin for k in select conrelid::regclass t, conname from pg_constraint where contype = 'c' and connamespace = 'public'::regnamespace loop
           execute format('alter table %s drop constraint %I', k.t, k.conname); end loop; end $$`,
      );
      await run(
        `select set_config('session_replication_role', 'replica', true), set_config('zack.hidden', '{${w.management.project}}', true), set_config('zack.outside', 'true', true)`,
      );
      await run(
        `create temp table gone on commit drop as select x as id from acl.below_${target}(1) x`,
      );
      const cleared = new Set<string>();
      for (const { from, column, to } of keys) {
        if (to !== target) continue;
        const touched = await run(
          `${
            column === "of_ref"
              ? `update win set of_ref = null where of_ref in (select '${to}:' || ${to === "project" ? `slug from project where id` : `id from public.${to} where id`} in (select id from gone))`
              : `update public."${from}" set "${column}" = null where "${column}" in (select id from gone)`
          } returning 1`,
        );
        if (touched.length) cleared.add(from);
      }
      await run(
        `delete from public."${target}" where id in (select id from gone)`,
      );
      const kinds = new Set(
        rows<{ kind: string }>(
          await tx.execute(
            sql`select kind from jsonb_to_recordset(acl.detached(${JSON.stringify(before)}::text::jsonb)) as x(kind text)`,
          ),
        ).map(({ kind }) => kind),
      );
      for (const kind of kinds) named.add(kind);
      // What hangs on a named row, or went with the deleted one, needs no name.
      const known = new Set([...kinds, target]);
      for (let size = 0; size !== known.size; ) {
        size = known.size;
        for (const { from, to } of all)
          if (known.has(to) && !cleared.has(from)) known.add(from);
      }
      for (const trace of await traces(tx, w.management.word, [w.tom])) {
        const table = trace.split(" ")[1];
        if (!known.has(table) && !accepted.has(table))
          missed.push(`${table} after ${target}`);
      }
    });
  expect(missed).toEqual([]);
  for (const kind of ["idea", "asset", "win", "meeting", "meeting_series"])
    expect(named).toContain(kind);
}, 120_000);

it("still deletes closed tasks, pages and sources", async () => {
  await takenBack(async (tx) => {
    const { idea } = await room(tx, "onyx");
    const founder = as(tx, w.founder);
    await tx.execute(sql`update idea_round set closed_at = now()`);
    const make = (title: string) =>
      callOp(founder, "task.create", {
        title: `Onyxwort ${title}`,
        project: "onyx",
        status: "todo",
      }) as Promise<{ num: number }>;
    const task = await make("figures");
    const other = await make("letter to the bank");
    await callOp(founder, "task.link", {
      id: task.num,
      to: other.num,
      kind: "blocks",
    });
    await callOp(founder, "comment.add", {
      id: task.num,
      text: `Onyxwort @${w.tom.handle}`,
    });
    await callOp(founder, "time.add", {
      task: task.num,
      description: "Onyxwort worked",
      date: "2026-06-09",
      duration: "1h",
    });
    await callOp(founder, "task.status", { id: task.num, status: "trash" });
    await callOp(founder, "task.delete", { id: task.num, time: "detach" });
    await callOp(founder, "doc.create", {
      slug: "onyx-page",
      title: "Onyxwort page",
      bodyMd: "Onyxwort",
      project: "onyx",
    });
    await tx.execute(
      sql`update doc set body_md = body_md || ' See [[onyx-page]].' where slug = 'handbook'`,
    );
    await callOp(founder, "doc.archive", { slug: "onyx-page" });
    await callOp(founder, "doc.delete", { slug: "onyx-page" });
    await callOp(founder, "idea.archive", { id: idea.num });
    await callOp(founder, "idea.delete", { id: idea.num });
    expect(await traces(tx, "onyxwort")).toEqual([]);
  });
});
