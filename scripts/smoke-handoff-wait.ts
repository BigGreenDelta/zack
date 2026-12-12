import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as sleep } from "node:timers/promises";
import { promisify } from "node:util";
import {
  callOp,
  createDb,
  type OpInput,
  type OpName,
  type OpOutput,
  schema,
} from "../packages/core/src/index.ts";

const exec = promisify(execFile);
const url = process.env.ZACK_SMOKE_URL ?? "http://127.0.0.1:4392";
assert.ok(["localhost", "127.0.0.1"].includes(new URL(url).hostname));
const dbUrl = new URL(process.env.DATABASE_URL ?? "");
assert.ok(["localhost", "127.0.0.1"].includes(dbUrl.hostname));
assert.equal(dbUrl.pathname, "/zack_uebergaben");
const conn = createDb(dbUrl.toString());
const dir = await mkdtemp(join(process.cwd(), ".handoff-proof-"));
const suffix = crypto.randomUUID().slice(0, 8);
const handle = `wait-${suffix}`;
const [owner] = await conn.db
  .insert(schema.actor)
  .values({
    kind: "human",
    name: "Testperson",
    handle: `person-${suffix}`,
    role: "owner",
  })
  .returning();
const ctx = {
  db: conn.db,
  actor: owner,
  now: new Date(),
  via: "system" as const,
};
const tokens: string[] = [];
try {
  await callOp(ctx, "agent.create", { handle });
  const human = await callOp(ctx, "token.create", { name: "Smoke" });
  const agent = await callOp(ctx, "token.create", {
    name: "Smoke",
    actor: handle,
  });
  tokens.push(human.id, agent.id);
  async function api<N extends OpName>(
    op: N,
    input: OpInput<N>,
    token = human.token,
  ): Promise<OpOutput<N>> {
    const reply = await fetch(`${url}/api/v1/op/${op}`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        authorization: `Bearer ${token}`,
      },
      body: JSON.stringify(input),
    });
    const result = await reply.json();
    if (!result.ok) throw Error(`${op} ${JSON.stringify(result.error)}`);
    return result.data;
  }
  async function cli<T>(...args: string[]): Promise<T> {
    const { stdout } = await exec(
      process.execPath,
      ["packages/cli/src/main.ts", ...args, "--json"],
      {
        timeout: 45000,
        env: {
          ...process.env,
          ZACK_TOKEN: agent.token,
          ZACK_URL: url,
          XDG_CONFIG_HOME: dir,
        },
      },
    );
    return JSON.parse(stdout).data;
  }
  const task = await api("task.create", {
    title: "Auswahl prüfen",
    assignee: handle,
    options: ["Text", "PDF"],
    multiple: true,
  });
  const batch =
    await cli<Extract<OpOutput<"request.wait">, { events: unknown[] }>>("wait");
  assert.ok(
    batch.events.some((e) => e.kind === "assignment" && e.task === task.num),
  );
  const next = cli<Extract<OpOutput<"request.wait">, { events: unknown[] }>>(
    "wait",
    "--since",
    "last",
  );
  const locks = join(dir, "zack");
  const lockFile = (await readdir(locks)).find((name) =>
    name.endsWith(".lock"),
  );
  assert.ok(lockFile);
  const probe = new DatabaseSync(join(locks, lockFile));
  const timeout = Date.now() + 15000;
  try {
    for (;;) {
      try {
        probe.exec("PRAGMA busy_timeout=0; BEGIN IMMEDIATE; ROLLBACK");
      } catch (error) {
        if (
          error instanceof Error &&
          /database is locked|database is busy/i.test(error.message)
        )
          break;
        throw error;
      }
      assert.ok(
        Date.now() < timeout,
        "First listener did not acquire the checkpoint",
      );
      await sleep(50);
    }
    await assert.rejects(
      cli("wait", "--since", "last"),
      (error: Error & { stdout?: string }) =>
        !!error.stdout?.includes("listener is using this checkpoint"),
    );
  } finally {
    probe.close();
  }
  await api("comment.add", { id: task.num, text: "Beide Formate prüfen." });
  assert.ok(
    (await next).events.some(
      (e) => e.cursor > batch.cursor && e.message.includes("Beide Formate"),
    ),
  );
  // This token can listen, but it has no registered agent connection.
  // A failed attempt to resume must leave the event available to the listener.
  await api("comment.add", {
    id: task.num,
    text: "Bitte im gleichen Thread weiterlesen.",
  });
  await assert.rejects(
    cli("wait", "--resume", "t3", "fixture-thread"),
    (error: Error & { stdout?: string }) =>
      !!error.stdout?.includes("Cannot resume"),
  );
  const retry = await cli<typeof batch>("wait");
  assert.ok(
    retry.events.some((event) => event.message.includes("im gleichen Thread")),
  );
  const taskAnswer = cli<OpOutput<"task.get">>(
    "task",
    "wait",
    `Z-${task.num}`,
    "--until-answered",
  );
  await sleep(600);
  await api(
    "task.answer",
    { id: task.num, selections: ["PDF", "Text"] },
    agent.token,
  );
  assert.deepEqual((await taskAnswer).selections, ["Text", "PDF"]);
  const q = {
    activity: "Ich prüfe die Vorlage.",
    blocker: "Die Auswahl fehlt.",
    question: "Welche Formate?",
    options: ["Text", "PDF"],
    recommended: "Text",
    reason: "Das ist lesbar.",
    fallback: "Ich nutze Text.",
    multiple: true,
    deadline: new Date(Date.now() + 60_000).toISOString(),
  };
  const ask = await api("request.ask", q, agent.token);
  type Answer = Extract<OpOutput<"request.wait">, { question: unknown }>;
  const wait = cli<Answer>("request", "wait", ask.id, "--until-answered");
  await sleep(600);
  await api("request.answer", { id: ask.id, selections: ["PDF", "Text"] });
  assert.deepEqual((await wait).selections, ["Text", "PDF"]);
  const late = await api(
    "request.ask",
    { ...q, deadline: new Date(Date.now() + 2500).toISOString() },
    agent.token,
  );
  const expired = await cli<Answer>(
    "request",
    "wait",
    late.id,
    "--until-answered",
  );
  assert.equal(expired.state, "fallback");
  assert.equal(expired.question.fallback, q.fallback);
  console.log(
    "CLI/HTTP passed: assignment, saved cursor, human comment, task selections, request selections and deadline fallback.",
  );
} finally {
  for (const id of tokens) await callOp(ctx, "token.revoke", { id });
  await conn.close();
  await rm(dir, { recursive: true, force: true });
}
