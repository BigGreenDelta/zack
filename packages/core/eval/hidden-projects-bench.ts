/**
 * Times the most used reads without the access rules, with rules but no group,
 * and with four of 40 projects closed. Use an empty database of its own:
 * DATABASE_URL=... bun packages/core/eval/hidden-projects-bench.ts
 */
import { sql } from "drizzle-orm";
import {
  type Actor,
  callOp,
  createDb,
  type OpContext,
  type OpName,
  schema as s,
} from "../src/index.ts";

const url = process.env.DATABASE_URL;
if (!url) throw new Error("DATABASE_URL is required.");
const connection = createDb(url);
const { db } = connection;
await connection.migrate();
const now = new Date();
const run = (text: string) => db.execute(sql.raw(text));
if (!(await db.select().from(s.actor)).length)
  await db.transaction(async (tx) => {
    const run = (text: string) => tx.execute(sql.raw(text));
    await run(
      `insert into actor (kind, role, handle, name) values ('human','owner','boss','Bo'),('human','member','fee','Fee'),('human','member','tom','Tom')`,
    );
    await run(
      `insert into project (slug, name, tier) select 'project-' || i, 'Project ' || i, 'produkt' from generate_series(1, 40) i`,
    );
    await run(`insert into task (title, body, project_id, status, creator_id, assignee_id, due_on)
    select 'Task about ' || md5(i::text), repeat('Some words on budget and plan ' || md5(i::text) || ' ', 8), p.id,
      (array['todo','doing','done','backlog','done'])[1 + i % 5]::task_status, a.id, b.id, current_date + (i % 60 - 30)
    from generate_series(1, 5000) i join project p on p.slug = 'project-' || (1 + i % 40)
      join actor a on a.handle = 'boss' join actor b on b.handle = (array['fee','tom'])[1 + i % 2]`);
    await run(`insert into doc (slug, title, body_md, stand_md, project_id, created_by, updated_by, owner_id)
    select 'page-' || i, 'Page ' || md5(i::text), repeat('Long text on budget and plan ' || md5(i::text) || E'\\n\\n', 40), 'Stand ' || i, p.id, a.id, a.id, a.id
    from generate_series(1, 1500) i join project p on p.slug = 'project-' || (1 + i % 40) join actor a on a.handle = 'boss'`);
    await run(
      `insert into comment (task_id, author_id, body) select t.id, a.id, 'Comment on budget ' || t.num from task t join actor a on a.handle = 'fee'`,
    );
    await run(
      `insert into inbox_item (actor_id, kind, task_id) select assignee_id, 'assigned', id from task where num % 25 = 0`,
    );
    // The trigger on each entry looks rows up in the tables just filled.
    await run(`analyze`);
    await run(`insert into event (at, actor_id, via, op, entity, entity_id, before, after, changes, summary)
    select now() - (t.num || ' minutes')::interval, a.id, 'ui', 'task.update', 'task', t.id, null, jsonb_build_object('id', t.id, 'projectId', t.project_id, 'title', t.title),
      jsonb_build_array(jsonb_build_object('entity', 'task', 'id', t.id, 'before', null, 'after', jsonb_build_object('id', t.id, 'projectId', t.project_id, 'title', t.title))), 'Changed a task'
    from task t join actor a on a.handle = 'boss', generate_series(1, 3)`);
  });
await run(`analyze`);
const everyone = await db.select().from(s.actor);
const tom = everyone.find((a) => a.handle === "tom") as Actor;
const boss = everyone.find((a) => a.handle === "boss") as Actor;
const ctx: OpContext = { db, actor: tom, via: "ui", now, memoryModel: null };
const calls: [OpName, Record<string, unknown>][] = [
  ["task.list", { mine: true }],
  ["task.list", { project: "project-9" }],
  ["task.get", { id: 8 }],
  ["project.list", {}],
  ["project.get", { slug: "project-9" }],
  ["inbox.list", {}],
  ["search", { query: "budget plan" }],
  ["search", { query: "8f14e45fceea167a5a36dedd4bea2543" }],
  ["doc.list", {}],
  ["doc.get", { slug: "page-8" }],
  ["history.list", { limit: 50 }],
  ["prime", {}],
];
const n = Number(process.env.N ?? 11);
type Mode = { name: string; acl: string; actor: Actor };
const off = { name: "off", acl: "off", actor: tom };
const median = (times: number[]) =>
  times.sort((a, b) => a - b)[Math.floor(times.length / 2)].toFixed(1);
async function time(
  name: OpName,
  input: Record<string, unknown>,
  modes: Mode[],
) {
  // One after another in turn, so a busy machine hits all of them alike.
  const took = modes.map((): number[] => []);
  for (let i = 0; i < n + 2; i++)
    for (const [index, { acl, actor }] of modes.entries()) {
      process.env.ZACK_ACL = acl;
      const start = performance.now();
      await callOp({ ...ctx, actor }, name as "task.list", input);
      if (i >= 2) took[index].push(performance.now() - start);
    }
  return Object.fromEntries(
    modes.map(({ name }, index) => [name, median(took[index])]),
  );
}
async function all(title: string, modes: Mode[]) {
  console.log(title);
  for (const [name, input] of [
    ...calls,
    ["comment.add", { id: 8, text: "Hello" }] as (typeof calls)[number],
    // Pays the check of what a deletion would open (acl/deletions.ts).
    ["project.archive", { slug: "project-40" }] as (typeof calls)[number],
  ])
    console.log(
      `${name} ${JSON.stringify(input)}`.padEnd(36),
      JSON.stringify(await time(name, input, modes)),
    );
}
await all("No group", [off, { name: "on", acl: "on", actor: tom }]);
await run(`insert into ours_group (name) values ('Founders'), ('Team')`);
await run(
  `insert into ours_group_member select t.id, a.id from ours_group t, actor a where (t.name, a.handle) in (('Founders','fee'),('Team','tom'))`,
);
await run(
  `insert into ours_group_project select t.id, p.id, 'edit' from ours_group t, project p where t.name = 'Founders' and p.slug in ('project-1','project-2','project-3','project-4')`,
);
await all("Four projects closed", [
  off,
  { name: "owner", acl: "on", actor: boss },
  { name: "team", acl: "on", actor: tom },
]);
await connection.close();
