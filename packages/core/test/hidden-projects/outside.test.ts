import { sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { allowed } from "../../src/acl/agents.ts";
import type { OpContext } from "../../src/index.ts";
import * as w from "./world.ts";

/**
 * An agent with its own set calls every write at things that belong to no
 * project: a client, a playbook, a key bundle, a loose task or page. Nothing
 * outside its project may appear or change, whatever table it is in.
 */
let loose: w.World;
let unlimited: typeof w.agentB;
beforeAll(async () => {
  await w.createWorld();
  unlimited = await w.connect(w.founder, { name: "Gamma", access: "admin" });
  const call = async (name: string, input: Record<string, unknown>) => {
    const text = await w.answer(w.boss, name, input);
    const row = JSON.parse(text);
    expect(row.id, `${name} ${text}`).toBeDefined();
    return row as { id: string; num?: number };
  };
  const client = await call("client.create", { name: "Acme" });
  const task = await call("task.create", { title: "Loose task" });
  const page = await call("doc.create", {
    slug: "loose",
    title: "Loose",
    bodyMd: "Text",
  });
  const idea = await call("idea.create", { title: "Loose idea" });
  const [playbook] = await w.query<{ id: string; slug: string }>(
    `select id::text, slug from playbook limit 1`,
  );
  loose = {
    word: "acme",
    versions: [],
    project: "",
    ids: new Set(),
    values: {
      slug: ["loose", "acme"],
      text: ["acme", "loose", playbook.slug, "agent-a", "tom", "Text"],
      number: [task.num, idea.num],
      id: [client.id, task.id, page.id, idea.id, playbook.id, w.agentA.id],
      ref: [`task:${task.num}`, `idea:${idea.num}`],
    },
  };
}, 300_000);
afterAll(() => w.database.close());

/**
 * Rows about the caller itself or about the call: its history entry, its
 * session, machine and signals, its own request to a person.
 */
const bookkeeping = new Set([
  "agent_signal",
  // Proposed on a page it may read: the page itself changes with a yes only.
  "doc_suggestion",
  "event",
  "harness_session",
  "idempotency_key",
  "inbox_item",
  "session_signal",
  "session_subject",
  "session_wake",
  "worker",
]);

/** A fingerprint of every table without the rows of the agent's project. */
async function outside(tx: OpContext["db"]) {
  const run = async <T>(text: string) =>
    ((await tx.execute(sql.raw(text))) as unknown as { rows: T[] }).rows;
  await run(
    `select set_config('role', 'none', true), set_config('zack.hidden', '{${w.regular.project}}', true), set_config('zack.locked', '{${w.regular.project}}', true), set_config('zack.outside', 'true', true)`,
  );
  columns ??= (
    await run<{ name: string; key: string | null }>(
      `select c.relname as name, case when to_regprocedure('acl.below_' || c.relname || '(int)') is not null then
         (select a.attname from pg_index i join pg_attribute a on a.attrelid = i.indrelid and a.attnum = i.indkey[0]
          where i.indrelid = c.oid and i.indisprimary) end as key
       from pg_class c where c.relkind = 'r' and c.relnamespace = 'public'::regnamespace order by 1`,
    )
  ).filter(({ name }) => !bookkeeping.has(name));
  const [row] = await run<Record<string, string>>(
    `select ${columns
      .map(
        ({ name, key }) =>
          `(select count(*) || md5(coalesce(string_agg(t::text, '' order by t::text), '')) from public."${name}" t${
            name === "project"
              ? ` where id <> '${w.regular.project}'`
              : key
                ? ` where ${key} not in (select acl.below_${name}(1))`
                : ""
          }) as "${name}"`,
      )
      .join(", ")}`,
  );
  return row;
}
let columns: { name: string; key: string | null }[] | undefined;
let untouched: Record<string, string> | undefined;

/** Which operations changed something outside, with the tables. */
async function reached(actor: typeof w.agentB) {
  const found = new Map<string, Set<string>>();
  for (const op of w.writes) {
    for (const input of w.inputs(op, loose, true)) {
      await w.database.db
        .transaction(async (tx) => {
          untouched ??= await outside(tx);
          const { refused } = await w.call(tx, actor, op.name, input);
          if (!refused) {
            const after = await outside(tx);
            for (const [table, value] of Object.entries(after))
              if (untouched[table] !== value)
                found.set(
                  op.name,
                  (found.get(op.name) ?? new Set()).add(table),
                );
          }
          throw new Error("take back");
        })
        .catch((error: Error) => {
          if (error.message !== "take back") throw error;
        });
      if (found.has(op.name)) break;
    }
  }
  return found;
}
const listed = (found: Map<string, Set<string>>) =>
  [...found].map(([name, tables]) => `${name}: ${[...tables].join(", ")}`);

it("lets an agent with its own set leave nothing outside its projects", async () => {
  expect(listed(await reached(w.agentB))).toEqual([]);
}, 300_000);

it("lists only operations that exist", () => {
  // The two are HTTP routes of their own (crm.ts, files.ts).
  const names = new Set<string>(["crm", "file upload"]);
  for (const { name } of w.writes) names.add(name);
  expect([...allowed].filter((name) => !names.has(name))).toEqual([]);
});

// Without this the test above could pass because no call got anywhere.
it("reaches those things as an agent without a set", async () => {
  const found = listed(await reached(unlimited));
  console.log(`REACHED ${found.length}\n${found.join("\n")}`);
  expect(found.length).toBeGreaterThan(20);
}, 300_000);
