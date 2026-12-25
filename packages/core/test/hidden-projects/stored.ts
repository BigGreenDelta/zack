import { eq, sql } from "drizzle-orm";
import { expect } from "vitest";
import { resultRows, writeTransaction } from "../../src/db/index.ts";
import { Audit } from "../../src/events.ts";
import {
  type Actor,
  callOp,
  type ExtractionResult,
  FakeExtractor,
  type OpInput,
  type OpName,
  schema as s,
} from "../../src/index.ts";
import { receiveMeeting } from "../../src/meetings/arrive.ts";
import { tellSwitchedOff } from "../../src/ops/switched-off.ts";
import * as w from "./world.ts";

/** What the tests of the JSON columns share (stored-json.test.ts). */
export const hidden = "quarzmond";
export const management = `plan-${hidden}`;
export const regular = "plan-kolibriwort";

let count = 0;
export async function meeting(
  owner: Actor,
  text: string,
  result: Partial<ExtractionResult>,
) {
  const jobs: Promise<unknown>[] = [];
  const row = await receiveMeeting(
    {
      db: w.database.db,
      now: w.ctx(w.boss).now,
      extractor: new FakeExtractor({ tasks: [], timeline: [], ...result }),
      push: undefined,
      background: (job) => void jobs.push(job),
    },
    {
      provider: "slack",
      externalId: `round-${++count}`,
      title: `Round ${count}`,
      startedAt: "2026-06-10T07:00:00Z",
      endedAt: "2026-06-10T07:30:00Z",
      owner: owner.id,
      participants: [
        { name: owner.name, email: `${owner.handle}@example.test` },
      ],
      documents: [{ name: `notes-${count}`, kind: "transcript", text }],
      pending: 0,
    },
  );
  await Promise.all(jobs);
  if (!row) throw new Error("No meeting.");
  return row.id;
}
export const num = (world: w.World) => world.values.number[0] as number;
export const as = <N extends OpName>(
  actor: Actor,
  name: N,
  input: OpInput<N>,
) => callOp(w.ctx(actor), name, input);
export async function proposals(actor: Actor, id: string) {
  return (await as(actor, "meeting.get", { id })).proposals;
}
export async function without(run: () => Promise<void>) {
  await w.rights("group.member", {
    group: "Founders",
    person: "fee",
    member: false,
  });
  try {
    await run();
  } finally {
    await w.rights("group.member", {
      group: "Founders",
      person: "fee",
      member: true,
    });
  }
}

export const columns = () =>
  w.query<{ table: string; column: string; list: boolean }>(
    `select table_name as "table", column_name as "column", coalesce(column_default like '''[%', false) as list
     from information_schema.columns
     where table_schema = 'public' and data_type in ('json', 'jsonb') order by 1, 2`,
  );

/** One of each writer that names something hidden on a record others read. */
export async function plant() {
  const { db } = w.database;
  const [secret] = await db
    .select()
    .from(s.task)
    .where(eq(s.task.num, num(w.management)));
  const ids: string[] = [];
  // A model's suggestions on a source without a project.
  const jobs: Promise<void>[] = [];
  const evidence = "The plan waits for the bank.";
  const source = await callOp(
    {
      ...w.ctx(w.founder),
      extractor: new FakeExtractor({
        tasks: [],
        timeline: [],
        projectStatuses: [
          { project: management, text: "Waits.", evidence },
          { project: regular, text: "Waits.", evidence },
        ],
      }),
      background: (job) => void jobs.push(job),
    },
    "source.ingest",
    { kind: "transcript", title: "Loose talk", text: evidence },
  );
  await Promise.all(jobs);
  ids.push(source.id);
  await db.execute(
    sql`update source set meta = meta || ${JSON.stringify({ timelineSuggestions: [{ title: "Talk", kind: "note", project: management }] })}::text::jsonb where id = ${source.id}`,
  );
  // A meeting's proposals.
  const spoken = `Z-${secret.num} is on the list once more.`;
  const call = "Call the notary about it.";
  ids.push(
    await meeting(w.founder, `${spoken}\n${call}`, {
      tasks: [
        {
          title: "Once more",
          duplicateOf: secret.num,
          evidence: spoken,
          confidence: 0.9,
        },
        {
          title: "Call the notary",
          project: management,
          evidence: call,
          confidence: 0.8,
        },
      ],
    }),
  );
  // An agent's suggestion for an asset of the project, and one to move an
  // open asset into it.
  const asset = async (world: w.World) =>
    (
      await w.query<{ id: string }>(
        `select id from asset where project_id = '${world.project}' and title like 'Product%' limit 1`,
      )
    )[0].id;
  const [helper] = await db
    .insert(s.actor)
    .values({
      kind: "agent",
      handle: "helper",
      name: "Helper",
      ownerId: w.founder.id,
    })
    .returning();
  await as(helper, "asset.update", {
    id: await asset(w.management),
    title: `Better ${hidden}`,
  });
  // Outside of the transactions: the test database has one connection.
  const product = await asset(w.regular);
  const all = await columns();
  await writeTransaction(db, async (tx) => {
    const audit = new Audit(tx, {
      actorId: w.founder.id,
      via: "ui",
      op: "asset.update",
      at: new Date().toISOString(),
    });
    await audit.insert("portfolio_suggestion", {
      op: "asset.update",
      input: { id: product, project: management },
      base: { projectId: w.management.project },
      title: "Move the product",
      preview: `Project: ${management}`,
      authorId: w.agentA.id,
      recipientId: w.founder.id,
    });
    await audit.flush("Suggested a change.");
    // Someone switched off.
    await tx
      .update(s.task)
      .set({ assigneeId: null, status: "todo" })
      .where(eq(s.task.id, secret.id));
    await tellSwitchedOff(
      { ...w.ctx(w.boss), db: tx, audit, afterCommit: [], push: undefined },
      w.founder,
      w.agentA,
      { tasks: [secret] },
    );
  });
  // An agent changes a person's page: a card without a key to the page.
  await db.execute(
    sql`update doc set owner_id = ${w.founder.id} where slug = ${`page-${hidden}`}`,
  );
  await as(helper, "doc.edit", {
    slug: `page-${hidden}`,
    old: "Longer body",
    new: "Longest body",
  });
  // With the world's report and suggestion: every kind of card about a page.
  const kinds = await w.query<{ kind: string }>(
    `select distinct coalesce(meta->>'kind', kind::text) as kind from inbox_item
     where actor_id = '${w.founder.id}' and meta->>'doc' like '%-${hidden}' order by 1`,
  );
  expect(kinds.map(({ kind }) => kind)).toEqual([
    "doc_change",
    "doc_report",
    "doc_suggestions",
  ]);
  // A task that left the project keeps the value of its field, also in JSON
  // in its history.
  const moved = await as(w.founder, "task.create", {
    title: "Loose errand",
    project: management,
    customFields: { [`Field ${hidden}`]: `Red ${hidden}` },
  });
  await as(w.founder, "task.update", {
    id: moved.num,
    project: regular,
    openToEveryone: true,
  } as never);
  expect(
    await w.query(
      `select v.id from ours_task_field_value v join task t on t.id = v.task_id
       where t.num = ${moved.num} and t.project_id = '${w.regular.project}'`,
    ),
  ).toHaveLength(1);
  ids.push(`Z-${moved.num}`, moved.id);
  // The rows of a week.
  await as(w.founder, "time.copy_week", {
    from: "2026-06-08",
    to: "2026-06-15",
  });
  // A key and a hand-over for the task, from a record outside of it.
  const [bundle] = await w.query<{ id: string }>(
    `insert into key_bundle (owner_id, name, purpose, variables, machines) values ('${w.founder.id}', 'loose', 'Purpose', '{TOKEN}', '{}') returning id`,
  );
  await db.insert(s.keyLease).values({
    id: crypto.randomUUID(),
    vouched: false,
    batchId: crypto.randomUUID(),
    requesterId: w.agentB.id,
    personId: w.founder.id,
    stage: "person",
    requested: ["TOKEN"],
    selected: ["TOKEN"],
    context: {
      reason: "Needed",
      taskId: secret.id,
      runId: null,
      deadline: "2026-06-11T09:00:00Z",
    },
    scope: { workerId: null, needsOwner: false },
    bundleId: bundle.id,
    revision: 1,
    minutes: 10,
    automatic: false,
  });
  await db.execute(
    sql`update request set handoff = ${JSON.stringify({ capability: null, evidenceNeeded: "", workTaskId: secret.id })}::text::jsonb
      where id in (select r.id from request r join task t on t.id = r.task_id where t.project_id = ${w.regular.project})`,
  );
  // And the marker in every JSON column of every row of the project.
  const rows = `select set_config('zack.hidden', '{${w.management.project}}', true), set_config('zack.outside', 'true', true)`;
  const covered = new Set(
    (
      await w.query<{ name: string }>(
        `select substr(proname, 7) as name from pg_proc where pronamespace = 'acl'::regnamespace and proname like 'below\\_%'`,
      )
    ).map(({ name }) => name),
  );
  let filled = 0;
  await db.transaction(async (tx) => {
    await tx.execute(sql.raw(rows));
    for (const { table, column, list } of all)
      if (covered.has(table) && table !== "event") {
        const mark = JSON.stringify({ marker: hidden });
        const done = resultRows<{ n: number }>(
          await tx.execute(
            sql.raw(
              `with x as (update public."${table}" set "${column}" = case when ${list} or jsonb_typeof("${column}") = 'array' then '[${mark}]' else coalesce("${column}", '{}') || '${mark}' end
               where id in (select acl.below_${table}(1)) returning 1) select count(*)::int as n from x`,
            ),
          ),
        );
        filled += done[0].n;
      }
  });
  expect(filled).toBeGreaterThan(20);
  return ids;
}

/** Every trace of the hidden project in what this person can read. */
export async function tracesFor(actor: Actor, ids: string[]) {
  // Read around the open project, where those records are.
  const near: w.World = {
    ...w.regular,
    values: {
      ...w.regular.values,
      id: [...ids, ...w.regular.values.id],
      text: [...w.regular.values.text, "2026-06-15", "loose"],
    },
  };
  const traces: string[] = [];
  for (const op of w.reads)
    for (const input of [
      ...w.inputs(op, near, true),
      ...("limit" in op.input.shape ? [{ limit: 200 }] : []),
      ...(op.name === "time.week"
        ? [{ week: "2026-06-15", actor: "fee" }]
        : []),
    ]) {
      const text = await w.answer(actor, op.name, input);
      const found = w.trace(text, input, w.management);
      if (found) traces.push(`${op.name} ${JSON.stringify(input)}: ${found}`);
    }
  return traces;
}
