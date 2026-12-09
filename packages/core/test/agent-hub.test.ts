import { randomBytes, randomUUID } from "node:crypto";
import { and, asc, desc, eq, gt } from "drizzle-orm";
import { afterAll, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  schema,
} from "../src/index.ts";

// Two people and three agents, as in the walk-through: Robin owns a laptop
// and a server agent, Sasha owns one agent. All names are invented.
const start = new Date("2026-12-09T10:00:00Z");
const at = (minutes: number) => new Date(+start + minutes * 60_000);
const bus = new EventBus();
let database: Awaited<ReturnType<typeof createTestDb>>;
let robin: Actor;
let sasha: Actor;
let laptop: Actor; // robin's claude
let server: Actor; // robin's codex
let other: Actor; // sasha's claude
let clock = 0;

function ctx(actor: Actor, minutes = clock): OpContext {
  return { db: database.db, bus, via: "api", actor, now: at(minutes) };
}
async function actorRow(id: string) {
  const [row] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.id, id));
  return row;
}
async function person(handle: string) {
  const [row] = await database.db
    .insert(schema.actor)
    .values({ kind: "human", role: "member", handle, name: handle })
    .returning();
  return row;
}
async function agent(handle: string, owner: Actor) {
  const [row] = await database.db
    .insert(schema.actor)
    .values({ kind: "agent", handle, name: handle, ownerId: owner.id })
    .returning();
  await database.db.insert(schema.apiToken).values({
    actorId: row.id,
    name: handle,
    prefix: `zk_${randomUUID().slice(0, 8)}`,
    tokenHash: randomUUID(),
  });
  return row;
}
/** Marks an agent as connected now (its token was used). */
async function online(...agents: Actor[]) {
  for (const a of agents)
    await database.db
      .update(schema.apiToken)
      .set({ lastUsedAt: at(clock).toISOString() })
      .where(eq(schema.apiToken.actorId, a.id));
}
async function signalsFor(a: Actor, since = 0) {
  return database.db
    .select()
    .from(schema.agentSignal)
    .where(
      and(
        eq(schema.agentSignal.agentId, a.id),
        gt(schema.agentSignal.cursor, since),
      ),
    )
    .orderBy(asc(schema.agentSignal.cursor));
}
async function cursorOf(a: Actor) {
  const [last] = await database.db
    .select({ cursor: schema.agentSignal.cursor })
    .from(schema.agentSignal)
    .where(eq(schema.agentSignal.agentId, a.id))
    .orderBy(desc(schema.agentSignal.cursor))
    .limit(1);
  return last?.cursor ?? 0;
}
const deadline = (minutes = 120) => at(clock + minutes).toISOString();

beforeAll(async () => {
  database = await createTestDb();
  await enableTestAreas(database.db);
  vi.stubEnv("ZACK_REQUEST_SECRET_KEY", randomBytes(32).toString("base64"));
  vi.stubEnv("ZACK_KEYS_SECRET", randomBytes(32).toString("base64"));
  robin = await person("robin");
  sasha = await person("sasha");
  await database.db
    .update(schema.actor)
    .set({ role: "owner" })
    .where(eq(schema.actor.id, robin.id));
  robin = await actorRow(robin.id);
  laptop = await agent("claude-robin", robin);
  server = await agent("codex-robin", robin);
  other = await agent("claude-sasha", sasha);
}, 30_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await database?.close();
});
beforeEach(() => {
  clock += 90;
});

// Item 1: talking on a task.

it("signals an agent another agent @-mentions in a comment", async () => {
  await online(laptop, other);
  const task = await callOp(ctx(sasha), "task.create", {
    title: "Staging-Datenbank prüfen",
    assignee: other.handle,
    confirmed: true,
  });
  const since = await cursorOf(laptop);
  await callOp(ctx(other), "comment.add", {
    id: task.num,
    text: "@claude-robin welche Postgres-Version läuft auf Staging?",
  });
  const [mention] = await signalsFor(laptop, since);
  expect(mention).toMatchObject({
    kind: "mention",
    taskId: task.id,
    actorId: other.id,
    hop: 1,
  });
  expect(mention.message).toContain(`Z-${task.num}`);
  expect(mention.message).toContain("@claude-sasha");
  expect(mention.message).toContain("comment.list");
});

it("signals the agent assigned to a task when another agent comments on it", async () => {
  const task = await callOp(ctx(sasha), "task.create", {
    title: "Schema-Migration vorbereiten",
    assignee: other.handle,
    confirmed: true,
  });
  const since = await cursorOf(other);
  await callOp(ctx(laptop), "comment.add", {
    id: task.num,
    text: "Ich habe die Migration lokal getestet, sie läuft in 3 Sekunden.",
  });
  const signals = await signalsFor(other, since);
  expect(signals).toHaveLength(1);
  expect(signals[0]).toMatchObject({
    kind: "task",
    taskId: task.id,
    actorId: laptop.id,
  });
  // The author hears nothing about its own comment.
  expect(await signalsFor(laptop, await cursorOf(laptop))).toEqual([]);
});

it("signals an agent a person @-mentions, once even when it is also the assignee", async () => {
  const task = await callOp(ctx(robin), "task.create", {
    title: "Release-Notizen schreiben",
    assignee: server.handle,
    confirmed: true,
  });
  const since = await cursorOf(server);
  await callOp(ctx(robin), "comment.add", {
    id: task.num,
    text: "@codex-robin bitte auch die Migration erwähnen.",
  });
  const signals = await signalsFor(server, since);
  expect(signals.map((s) => s.kind)).toEqual(["mention"]);
  expect(signals[0].hop).toBe(0);
});

// Item 3: fan-out.

it("signals every waiting agent once when a blocking task is done, and task.get shows its status", async () => {
  const blocker = await callOp(ctx(sasha), "task.create", {
    title: "Zahlungsschlüssel anlegen",
    assignee: other.handle,
    confirmed: true,
  });
  const first = await callOp(ctx(robin), "task.create", {
    title: "Checkout an Zahlung anbinden",
    assignee: server.handle,
    confirmed: true,
  });
  const second = await callOp(ctx(robin), "task.create", {
    title: "Rechnungen an Zahlung anbinden",
    assignee: server.handle,
    confirmed: true,
  });
  await callOp(ctx(server), "task.link", {
    id: blocker.num,
    to: first.num,
    kind: "blocks",
  });
  await callOp(ctx(server), "task.link", {
    id: blocker.num,
    to: second.num,
    kind: "blocks",
  });
  const since = await cursorOf(server);
  await callOp(ctx(other), "task.status", {
    id: blocker.num,
    status: "done",
    note: "Schlüssel liegt in zahlung/PAY_API_KEY",
  });
  const signals = await signalsFor(server, since);
  // One signal per receiver per cause, naming both blocked tasks.
  expect(signals).toHaveLength(1);
  expect(signals[0]).toMatchObject({ kind: "blocker", actorId: other.id });
  expect(signals[0].message).toContain(`Z-${blocker.num}`);
  expect(signals[0].message).toContain(`Z-${first.num}`);
  expect(signals[0].message).toContain(`Z-${second.num}`);
  expect(signals[0].message).toContain("done");
  const blocked = await callOp(ctx(server), "task.get", { id: first.num });
  expect(blocked.links).toContainEqual(
    expect.objectContaining({
      from: blocker.num,
      to: first.num,
      kind: "blocks",
      fromStatus: "done",
    }),
  );
});

it("signals the agent creator and asker when another agent closes or trashes a task", async () => {
  const task = await callOp(ctx(laptop), "task.create", {
    title: "Testdaten für Staging erzeugen",
    assignee: server.handle,
    confirmed: true,
  });
  const since = await cursorOf(laptop);
  await callOp(ctx(server), "task.status", {
    id: task.num,
    status: "trash",
  });
  const signals = await signalsFor(laptop, since);
  expect(signals).toHaveLength(1);
  expect(signals[0]).toMatchObject({
    kind: "task",
    taskId: task.id,
    actorId: server.id,
  });
  expect(signals[0].message).toContain("trash");
});

it("stops a chain of agent-caused signals at eight hops with one line to the owners' history", async () => {
  const task = await callOp(ctx(sasha), "task.create", {
    title: "Kette prüfen",
    assignee: other.handle,
    confirmed: true,
  });
  const before = await cursorOf(laptop);
  // Two agents keep mentioning each other on the same task.
  for (let turn = 0; turn < 10; turn++) {
    const [from, to] = turn % 2 ? [laptop, other] : [other, laptop];
    await callOp(ctx(from, clock + turn), "comment.add", {
      id: task.num,
      text: `@${to.handle} Runde ${turn + 1}`,
    });
  }
  const hops = [
    ...(await signalsFor(laptop, before)),
    ...(await signalsFor(other, before)),
  ]
    .filter((s) => s.kind === "mention" && s.taskId === task.id)
    .map((s) => s.hop)
    .sort((a, b) => a - b);
  expect(hops).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
  const history = await callOp(ctx(sasha), "history.list", {
    task: task.num,
  });
  const capped = history.filter(
    (entry: { op: string }) => entry.op === "signal.capped",
  );
  expect(capped).toHaveLength(1);
  expect(capped[0].summary).toContain("8");
  // A person's comment starts a new chain.
  const reset = await cursorOf(laptop);
  await callOp(ctx(sasha, clock + 20), "comment.add", {
    id: task.num,
    text: "@claude-robin weiter so",
  });
  expect((await signalsFor(laptop, reset))[0]).toMatchObject({ hop: 0 });
});
