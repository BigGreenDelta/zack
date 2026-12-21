import { and, eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { generateVAPIDKeys } from "web-push";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";
import {
  getConfiguredPush,
  getPushHealth,
  type PushService,
} from "../src/push.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let leo: Actor;
let jp: Actor;
let ada: Actor;
let agent: Actor;
const jobs: Promise<void>[] = [];
const send = vi.fn<PushService["send"]>().mockResolvedValue(201);
const as = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now: new Date(),
  push: { publicKey: "test", origin: "https://zack.example.test", send },
  background: (job) => jobs.push(job),
});
async function pushes() {
  await Promise.all(jobs.splice(0));
  const messages = send.mock.calls.map(([device, payload, , urgency]) => ({
    actorId: device.actorId,
    urgency,
    ...JSON.parse(payload).notification,
  }));
  send.mockClear();
  return messages;
}
beforeAll(async () => {
  database = await createTestDb();
  const users = await database.db
    .insert(schema.user)
    .values(
      ["leo", "jp", "ada"].map((id) => ({
        id,
        name: id,
        email: `${id}@example.test`,
      })),
    )
    .returning();
  leo = await provisionActor(database.db, users[0]);
  await enableTestAreas(database.db);
  jp = await provisionActor(database.db, users[1]);
  ada = await provisionActor(database.db, users[2]);
  for (const actor of [leo, jp, ada])
    await callOp(as(actor), "push.subscribe", {
      endpoint: `https://fcm.googleapis.com/fcm/send/${actor.id}`,
      p256dh: "A".repeat(87),
      auth: "B".repeat(22),
      device: actor.handle,
    });
  const created = await callOp(as(leo), "agent.create", { handle: "helper" });
  [agent] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.id, created.id));
}, 60_000);
afterAll(async () => {
  await pushes();
  await database?.close();
});

it("delivers Leo's proof to JP once without adding a waiting card", async () => {
  const task = await callOp(as(jp), "task.create", {
    title: "Check invoice",
    assignee: leo.handle,
  });
  expect(await pushes()).toMatchObject([{ actorId: leo.id, urgency: "high" }]);
  const note = "Paid invoice 123";
  await callOp(as(leo), "task.status", { id: task.num, status: "done", note });
  await callOp(as(leo), "task.status", { id: task.num, status: "done" });
  expect(await pushes()).toMatchObject([
    {
      actorId: jp.id,
      urgency: "high",
      title: `@leo completed Z-${task.num}`,
      body: `Z-${task.num} · Check invoice — ${note}`,
      app_badge: "0",
    },
  ]);
  const history = await database.db
    .select()
    .from(schema.event)
    .where(eq(schema.event.op, "task.status"));
  expect(history).toMatchObject([
    {
      actorId: leo.id,
      after: { status: "done" },
      changes: expect.arrayContaining([
        expect.objectContaining({
          entity: "comment",
          after: expect.objectContaining({ body: note }),
        }),
      ]),
    },
  ]);
});

it("only announces the last dependency and signals each affected agent once", async () => {
  const first = await callOp(as(leo), "task.create", {
    title: "First blocker",
  });
  const last = await callOp(as(agent), "task.create", {
    title: "Last blocker",
    assignee: leo.handle,
    confirmed: true,
  });
  const human = await callOp(as(leo), "task.create", {
    title: "Release",
    assignee: jp.handle,
  });
  const unassigned = await callOp(as(ada), "task.create", {
    title: "Publish",
    assignee: null,
  });
  const delegated = await callOp(as(leo), "task.create", {
    title: "Review",
    assignee: agent.handle,
  });
  await callOp(as(leo), "task.link", {
    id: first.num,
    to: human.num,
    kind: "blocks",
  });
  for (const task of [human, unassigned, delegated])
    await callOp(as(leo), "task.link", {
      id: last.num,
      to: task.num,
      kind: "blocks",
    });
  await pushes();
  await callOp(as(leo), "task.status", { id: first.num, status: "done" });
  expect(await pushes()).toEqual([]);
  await callOp(as(leo), "task.status", {
    id: last.num,
    status: "done",
    note: "Verified",
  });
  const delivered = await pushes();
  expect(delivered).toHaveLength(2);
  expect(delivered).toContainEqual(
    expect.objectContaining({
      actorId: jp.id,
      urgency: "high",
      body: expect.stringContaining(
        `Z-${human.num} · Release — @leo completed Blocker Z-${last.num}`,
      ),
    }),
  );
  expect(delivered).toContainEqual(
    expect.objectContaining({
      actorId: ada.id,
      urgency: "high",
      title: "Blocker cleared",
    }),
  );
  const signals = await database.db
    .select()
    .from(schema.agentSignal)
    .where(eq(schema.agentSignal.agentId, agent.id));
  expect(
    signals.filter((s) => s.taskId === delegated.id && s.kind === "blocker"),
  ).toHaveLength(1);
  expect(
    signals.filter((s) => s.taskId === last.id && s.kind === "task"),
  ).toHaveLength(1);
});

it.each(["assignee", "creator"])(
  "wakes the agent %s only after the last blocker closes",
  async (recipient) => {
    const first = await callOp(as(leo), "task.create", { title: "Build" });
    const last = await callOp(as(leo), "task.create", { title: "Test" });
    const assigned = recipient === "assignee";
    const dependent = await callOp(as(assigned ? leo : agent), "task.create", {
      title: "Deploy",
      assignee: assigned ? agent.handle : null,
    });
    for (const blocker of [first, last])
      await callOp(as(leo), "task.link", {
        id: blocker.num,
        to: dependent.num,
        kind: "blocks",
      });
    const wakes = () =>
      database.db
        .select({ agentId: schema.agentSignal.agentId })
        .from(schema.agentSignal)
        .where(
          and(
            eq(schema.agentSignal.taskId, dependent.id),
            eq(schema.agentSignal.kind, "blocker"),
          ),
        );
    await callOp(as(leo), "task.status", { id: first.num, status: "done" });
    expect(await wakes()).toEqual([]);
    await callOp(as(leo), "task.status", { id: last.num, status: "done" });
    expect(await wakes()).toEqual([{ agentId: agent.id }]);
  },
);

it("routes comments once per participant, excluding self, mentions already sent and agent logs", async () => {
  const task = await callOp(as(jp), "task.create", {
    title: "Collect feedback",
    assignee: leo.handle,
  });
  await pushes();
  await callOp(as(ada), "comment.add", { id: task.num, text: "Please review" });
  const comments = await pushes();
  expect(comments.map((m) => m.actorId).sort()).toEqual([jp.id, leo.id].sort());
  expect(comments.every((m) => m.body.includes("Please review"))).toBe(true);
  await callOp(as(leo), "comment.add", {
    id: task.num,
    text: "@jp Looks good",
  });
  expect(await pushes()).toMatchObject([
    { actorId: jp.id, title: "You were mentioned" },
  ]);
  await callOp(as(agent), "comment.add", {
    id: task.num,
    text: "Build running",
  });
  const own = await callOp(as(leo), "task.create", { title: "My own task" });
  await callOp(as(leo), "comment.add", { id: own.num, text: "Reminder" });
  await callOp(as(leo), "task.status", { id: own.num, status: "done" });
  expect(await pushes()).toEqual([]);
});

it("retries network failures once and records only the final delivery status", async () => {
  const before = getPushHealth();
  send
    .mockRejectedValueOnce(new Error("network error"))
    .mockResolvedValueOnce(503);
  const task = await callOp(as(jp), "task.create", {
    title: "Retry",
    assignee: leo.handle,
  });
  expect((await pushes()).map((m) => m.actorId)).toEqual([leo.id, leo.id]);
  expect(getPushHealth()).toMatchObject({
    failedCount: before.failedCount + 1,
    lastStatus: 503,
    lastErrorAt: expect.any(String),
  });
  expect((await callOp(as(leo), "task.get", { id: task.num })).status).toBe(
    "todo",
  );
  await callOp(as(leo), "task.status", { id: task.num, status: "done" });
  await pushes();
  expect(getPushHealth()).toMatchObject({
    sentCount: before.sentCount + 1,
    lastStatus: 201,
  });
});

it("pushes the agent's direct reply once, then leaves progress logs quiet", async () => {
  const task = await callOp(as(jp), "task.create", {
    title: "Agent check",
    assignee: agent.handle,
  });
  await callOp(as(jp), "comment.add", {
    id: task.num,
    text: "Is the invoice ready?",
  });
  await callOp(as(agent), "comment.add", {
    id: task.num,
    text: "The invoice is ready.",
  });
  await callOp(as(agent), "comment.add", {
    id: task.num,
    text: "Updating internal status.",
  });
  expect(await pushes()).toMatchObject([
    { actorId: jp.id, body: expect.stringContaining("The invoice is ready.") },
  ]);
});

it("reloads VAPID credentials without exposing them in delivery health", () => {
  const keys = generateVAPIDKeys();
  try {
    vi.stubEnv("BETTER_AUTH_URL", "https://zack.example.test");
    vi.stubEnv("VAPID_PUBLIC_KEY", keys.publicKey);
    vi.stubEnv("VAPID_PRIVATE_KEY", keys.privateKey);
    vi.stubEnv("VAPID_SUBJECT", "mailto:push@example.test");
    expect(getConfiguredPush()?.publicKey).toBe(keys.publicKey);
    expect(getPushHealth().configured).toBe(true);
    expect(JSON.stringify(getPushHealth())).not.toContain(keys.privateKey);
    vi.stubEnv("VAPID_PRIVATE_KEY", "");
    expect(getPushHealth().configured).toBe(false);
  } finally {
    vi.unstubAllEnvs();
    getConfiguredPush();
  }
});
