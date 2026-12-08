import { randomUUID } from "node:crypto";
import { afterAll, beforeAll, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  callOp,
  type OpContext,
  schema,
  sendWorkNotices,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: OpContext["actor"];
let agent: OpContext["actor"];
let other: OpContext["actor"];

const base = Date.parse("2026-07-07T08:00:00Z");
const at = (seconds: number) => new Date(base + seconds * 1000);
const ctx = (actor = owner, seconds = 0): OpContext => ({
  actor,
  db: database.db,
  via: "api",
  now: at(seconds),
});

beforeAll(async () => {
  database = await createTestDb();
  [owner] = await database.db
    .insert(schema.actor)
    .values({
      kind: "human",
      role: "owner",
      name: "Owner",
      handle: "owner",
    })
    .returning();
  [agent, other] = await database.db
    .insert(schema.actor)
    .values([
      { kind: "agent", name: "Agent", handle: "agent", ownerId: owner.id },
      { kind: "agent", name: "Other", handle: "other", ownerId: owner.id },
    ])
    .returning();
}, 30_000);
afterAll(async () => {
  await database?.close();
});

async function machine(
  overrides: { dailyCap?: number; concurrency?: number } = {},
) {
  const pulse = {
    workerId: randomUUID(),
    machine: "worker",
    platform: "linux",
    version: "fixture",
    harnesses: ["fixture"],
    dailyCap: 20,
    concurrency: 1,
    allowedDirectories: 0,
    ...overrides,
  };
  await callOp(ctx(agent), "worker.pulse", pulse);
  return pulse;
}

async function task(title: string, assignee = agent.handle) {
  return callOp(ctx(), "task.create", { title, assignee });
}

it("claims once, enforces capacity, releases unlaunched claims and blocks uncertain repeats", async () => {
  const worker = await machine();
  const secondWorker = await machine();
  const first = await task("Lease fixture");
  const second = await task("Capacity fixture");
  const take = (task: number, runner: string = worker.workerId, seconds = 1) =>
    callOp(ctx(agent, seconds), "run.start", {
      task,
      executor: "fixture",
      runner,
      workerId: runner,
    });
  expect(
    (await callOp(ctx(agent, 1), "worker.queue", workerId(worker))).tasks,
  ).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ num: first.num, project: null }),
    ]),
  );
  const results = await Promise.allSettled([
    take(first.num),
    take(first.num, secondWorker.workerId),
  ]);
  expect(
    results.filter((result) => result.status === "fulfilled"),
  ).toHaveLength(1);
  const started = results.flatMap((item) =>
    item.status === "fulfilled" ? [item.value] : [],
  )[0];
  await expect(take(second.num, started.runner)).rejects.toMatchObject({
    code: "conflict",
  });
  await callOp(ctx(owner, 42), "sweep", {});
  expect(
    await callOp(ctx(owner, 42), "task.get", { id: first.num }),
  ).toMatchObject({ status: "todo", blocker: null });
  await callOp(ctx(agent, 43), "worker.pulse", worker);
  const retried = await take(first.num, worker.workerId, 44);
  await callOp(ctx(agent, 45), "run.heartbeat", {
    id: retried.id,
    runner: worker.workerId,
    launch: true,
  });
  await expect(
    callOp(ctx(agent, 46), "run.heartbeat", {
      id: retried.id,
      runner: worker.workerId,
      launch: true,
    }),
  ).rejects.toMatchObject({ code: "conflict" });
  await callOp(ctx(owner, 86), "sweep", {});
  expect(
    await callOp(ctx(owner, 86), "task.get", { id: first.num }),
  ).toMatchObject({
    status: "todo",
    blocker: expect.stringContaining("Prüfe"),
  });
});

const workerId = <T extends { workerId: string }>(worker: T) => ({
  workerId: worker.workerId,
});

it("applies personal defaults and lets only the original worker resume a waiting session", async () => {
  const worker = await machine();
  const selection = {
    agent: agent.handle,
    harness: "fixture",
    workerId: worker.workerId,
  };
  await callOp(ctx(), "worker.set-default", { scope: "personal", selection });
  const queued = await task("Question fixture", owner.handle);
  await callOp(ctx(owner, 1), "worker.assign", { task: queued.num });
  const run = await callOp(ctx(agent, 2), "run.start", {
    task: queued.num,
    executor: "fixture",
    runner: worker.workerId,
    ...workerId(worker),
  });
  const id = { id: run.id };
  const lease = { ...id, runner: worker.workerId };
  await callOp(ctx(agent, 3), "run.heartbeat", { ...lease, launch: true });
  await callOp(ctx(agent, 4), "run.finish", {
    ...lease,
    outcome: "needs_input",
    evidence: "Welches Format soll ich nehmen?",
    externalRef: "session-1",
  });
  await callOp(ctx(owner, 5), "run.resume", { ...id, answer: "PDF" });
  await expect(
    callOp(ctx(other, 6), "run.continue", lease),
  ).rejects.toMatchObject({ code: "forbidden" });
  await expect(
    callOp(ctx(agent, 6), "run.continue", lease),
  ).resolves.toMatchObject({
    id: run.id,
    externalRef: "session-1",
    answer: "PDF",
  });
  await expect(
    callOp(ctx(agent, 7), "run.continue", lease),
  ).rejects.toMatchObject({ code: "conflict" });
  await callOp(ctx(agent, 8), "run.finish", {
    ...lease,
    outcome: "done",
    evidence: "PDF geprüft",
  });
  expect(await callOp(ctx(), "task.get", { id: queued.num })).toMatchObject({
    status: "review",
  });
});

it("stops a paused worker, enforces its daily cap and retires a disconnected identity", async () => {
  const worker = await machine({ dailyCap: 1, concurrency: 2 });
  const first = await task("Pause fixture");
  const second = await task("Daily cap fixture");
  const input = {
    task: first.num,
    executor: "fixture",
    runner: worker.workerId,
    ...workerId(worker),
  };
  const run = await callOp(ctx(agent, 1), "run.start", input);
  await expect(
    callOp(ctx(other, 2), "worker.control", {
      ...workerId(worker),
      state: "paused",
    }),
  ).rejects.toMatchObject({ code: "forbidden" });
  await callOp(ctx(owner, 2), "worker.control", {
    ...workerId(worker),
    state: "paused",
  });
  expect(
    await callOp(ctx(agent, 3), "run.heartbeat", {
      id: run.id,
      runner: worker.workerId,
    }),
  ).toMatchObject({ cancelRequestedAt: expect.any(String) });
  expect(await callOp(ctx(agent, 3), "worker.queue", workerId(worker))).toEqual(
    { tasks: [], waiting: [] },
  );
  await callOp(ctx(owner, 4), "worker.control", {
    ...workerId(worker),
    state: "ready",
  });
  await expect(
    callOp(ctx(agent, 5), "run.start", { ...input, task: second.num }),
  ).rejects.toThrow("daily");
  await callOp(ctx(owner, 6), "worker.control", {
    ...workerId(worker),
    state: "disconnected",
  });
  expect(await callOp(ctx(agent, 7), "worker.pulse", worker)).toMatchObject({
    state: "disconnected",
  });
  await expect(
    callOp(ctx(owner, 8), "worker.control", {
      ...workerId(worker),
      state: "ready",
    }),
  ).rejects.toMatchObject({ code: "conflict" });
});

it("retries hosted work notifications by stable ID and skips agent-written instructions", async () => {
  const webhook = await callOp(ctx(), "agent.create", {
    handle: "webhook-fixture",
  });
  await callOp(ctx(), "worker.delivery", {
    agent: webhook.handle,
    mode: "webhook",
    destination: "custom-bot",
  });
  const ready = await task("Notify safe fixture", webhook.handle);
  const draft = await callOp(ctx(other), "task.create", {
    title: "Agent-written fixture",
  });
  await callOp(ctx(owner, 1), "task.assign", {
    id: draft.num,
    assignee: webhook.handle,
  });
  await callOp(ctx(owner, 2), "task.approve", { id: draft.num });
  const attempts: Array<{ id: string; task: number }> = [];
  const send = async (notice: { id: string; task: number }) => {
    attempts.push(notice);
    if (attempts.length === 1) throw new Error("Webhook timed out.");
  };
  await sendWorkNotices(database.db, at(3), send);
  await sendWorkNotices(database.db, at(4), send);
  await sendWorkNotices(database.db, at(34), send);
  await sendWorkNotices(database.db, at(100), send);
  expect(attempts.map(({ task }) => task)).toEqual([ready.num, ready.num]);
  expect(attempts[0].id).toBe(attempts[1].id);
});
