import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  readPulse,
  schema as s,
} from "../src/index.ts";
import { listRelayChannels } from "../src/relay.ts";

/**
 * Reads that people and agents make constantly send a fixed number of
 * statements. Each case runs on few rows and on many and compares the counts.
 */
let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let agent: Actor;
let asker: Actor;
let connectionId: string;
const now = new Date("2026-12-20T10:00:00Z");
const ctx = (actor: Actor, extra: Partial<OpContext> = {}): OpContext => ({
  db: database.db,
  actor,
  via: "cli",
  now,
  tz: "Europe/Berlin",
  ...extra,
});
const many = <T>(length: number, make: (index: number) => T) =>
  Array.from({ length }, (_, index) => make(index));

beforeAll(async () => {
  database = await createTestDb();
  const { db } = database;
  await enableTestAreas(db);
  [owner] = await db
    .insert(s.actor)
    .values({ kind: "human", role: "owner", handle: "lea", name: "Lea" })
    .returning();
  [agent, asker] = await db
    .insert(s.actor)
    .values([
      { kind: "agent", handle: "helper", name: "Helper", ownerId: owner.id },
      { kind: "agent", handle: "asker", name: "Asker", ownerId: owner.id },
    ])
    .returning();
  await db
    .insert(s.oauthClient)
    .values({ id: "client", clientId: "client", redirectUris: [] });
  [{ id: connectionId }] = await db
    .insert(s.agentConnection)
    .values({
      clientId: "client",
      ownerId: owner.id,
      agentId: agent.id,
      scopes: ["zack:read", "zack:work"],
      issuedAt: now.toISOString(),
      lastUsedAt: now.toISOString(),
    })
    .returning();
}, 30_000);
afterAll(() => database.close());

const tasks = (count: number) =>
  database.db
    .insert(s.task)
    .values(
      many(count, (i) => ({
        title: `Task ${i}`,
        status: "todo" as const,
        creatorId: owner.id,
        assigneeId: agent.id,
      })),
    )
    .returning();
const signal = async (count: number) =>
  database.db.insert(s.agentSignal).values(
    (await tasks(count)).map((task) => ({
      agentId: agent.id,
      taskId: task.id,
      actorId: owner.id,
      kind: "comment",
      message: "Read task.get",
    })),
  );
/** The statements `read` sends now, and again after `grow` added rows. */
async function bounded(
  read: () => Promise<unknown>,
  grow: () => Promise<unknown>,
) {
  const few = await database.statements(read);
  await grow();
  expect(await database.statements(read)).toHaveLength(few.length);
  return few.length;
}

it("checks the signals an agent waits for in one read", async () => {
  await signal(2);
  await bounded(
    () => callOp(ctx(agent), "request.wait", { since: 0, seconds: 0 }),
    () => signal(40),
  );
});

it("hands a session its waiting signals in one read", async () => {
  const listener = ctx(agent, {
    connectionId,
    scopes: ["zack:read", "zack:work"],
  });
  // One receive reserves at most 16 signals: start above that.
  await signal(20);
  const read = () => callOp(listener, "session.receive", { mode: "wait" });
  const reset = async () => {
    await database.db.delete(s.sessionSignal);
    await database.db.delete(s.sessionWake);
  };
  expect((await read()).events).toHaveLength(16);
  await reset();
  await bounded(read, async () => {
    await reset();
    await signal(120);
  });
});

it("decides which open needs an agent may read in one read", async () => {
  const need = (count: number) =>
    database.db.insert(s.request).values(
      many(count, (i) => ({
        requesterId: asker.id,
        ownerId: owner.id,
        deadline: "2026-12-21T10:00:00Z",
        question: {
          activity: "Checks invoices",
          blocker: "",
          question: `Need ${i}`,
          options: [],
          recommended: "",
          reason: "",
          fallback: "",
        },
        handoff: {
          capability: null,
          evidenceNeeded: "A line",
          form: "text" as const,
        },
      })),
    );
  await need(1);
  const list = () =>
    callOp(ctx(agent, { connectionId }), "request.list", { available: true });
  expect((await list()).available).toMatchObject([
    { need: "Need 0", from: "asker" },
  ]);
  await bounded(list, () => need(9));
  await bounded(
    () => callOp(ctx(agent, { connectionId, readonly: true }), "prime", {}),
    () => need(9),
  );
});

it("reads the key screen without a query per collection", async () => {
  vi.stubEnv("ZACK_REQUEST_SECRET_KEY", Buffer.alloc(32, 7).toString("base64"));
  try {
    const [group] = await database.db
      .insert(s.keyGroup)
      .values({ name: "Team", members: [owner.id] })
      .returning();
    const collections = (count: number, prefix: string) =>
      database.db.insert(s.keyBundle).values(
        many(count, (i) => ({
          ownerId: asker.id,
          name: `${prefix}-${i}`,
          purpose: "Tests",
          variables: [],
          machines: [],
          groups: [group.id],
        })),
      );
    await collections(1, "few");
    const overview = () => callOp(ctx(owner), "key.overview", {});
    // Access through the group alone.
    expect((await overview()).bundles).toMatchObject([{ usable: true }]);
    await bounded(overview, () => collections(12, "many"));
  } finally {
    vi.unstubAllEnvs();
  }
});

it("keeps lists, the pulse and the relay at a fixed number of statements", async () => {
  const time = (rows: { id: string }[]) =>
    database.db.insert(s.timeEntry).values(
      rows.map((task, i) => ({
        actorId: owner.id,
        createdBy: owner.id,
        taskId: task.id,
        startedAt: new Date(+now - (i + 2) * 3_600_000).toISOString(),
        endedAt: new Date(+now - (i + 1) * 3_600_000).toISOString(),
        billable: false,
        source: "manual" as const,
      })),
    );
  const grow = async (count: number) => {
    const rows = await tasks(count);
    await time(rows);
    await database.db.insert(s.inboxItem).values(
      rows.map((task) => ({
        actorId: owner.id,
        kind: "assigned" as const,
        taskId: task.id,
      })),
    );
    await database.db.insert(s.relayMessage).values(
      rows.map((task) => ({
        channel: `task:${task.num}`,
        senderId: agent.id,
        body: "Done",
      })),
    );
  };
  const reads = {
    "task.list": () => callOp(ctx(owner), "task.list", { limit: 500 }),
    "inbox.list": () => callOp(ctx(owner), "inbox.list", {}),
    "project.list": () => callOp(ctx(owner), "project.list", {}),
    pulse: () => readPulse(ctx(owner)),
    relay: () => listRelayChannels(ctx(owner)),
  };
  await grow(2);
  const before: Record<string, number> = {};
  for (const [name, read] of Object.entries(reads))
    before[name] = (await database.statements(read)).length;
  await grow(30);
  const after: Record<string, number> = {};
  for (const [name, read] of Object.entries(reads))
    after[name] = (await database.statements(read)).length;
  expect(after).toEqual(before);
});
