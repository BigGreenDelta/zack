import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  invokeOpWithEvents,
  schema,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let member: Actor;
let memberAgent: Actor;
let ownerAgent: Actor;
const ctx = (actor = owner, at = "2026-04-20T12:00:00Z") => ({
  db: database.db,
  actor,
  via: "api" as const,
  now: new Date(at),
  tz: "Europe/Berlin",
});
beforeAll(async () => {
  database = await createTestDb();
  [owner, member] = await database.db
    .insert(schema.actor)
    .values([
      { kind: "human", role: "owner", handle: "owner", name: "Owner" },
      { kind: "human", role: "member", handle: "member", name: "Member" },
    ])
    .returning();
  [memberAgent, ownerAgent] = await database.db
    .insert(schema.actor)
    .values([
      {
        kind: "agent",
        ownerId: member.id,
        handle: "member-agent",
        name: "Member Agent",
      },
      {
        kind: "agent",
        ownerId: owner.id,
        handle: "owner-agent",
        name: "Owner Agent",
      },
    ])
    .returning();
  await callOp(ctx(), "project.create", {
    slug: "time-test",
    name: "Time Test",
    tier: "firma",
    hourlyRateCents: 12000,
    billable: true,
  });
}, 30000);
afterAll(async () => {
  await database?.close();
});

it("switches timers atomically and reverts the timer and task transition together", async () => {
  const task = await callOp(ctx(), "task.create", {
    title: "Test a timer",
    project: "time-test",
    assignee: member.handle,
  });
  const first = await callOp(ctx(member), "time.start", {
    project: "time-test",
    at: "2026-04-20T09:30:00+02:00",
  });
  expect(first.entry).not.toHaveProperty("amountCents");
  const next = await invokeOpWithEvents(ctx(member), "time.start", {
    task: task.num,
    at: "2026-04-20T08:30:00Z",
  });
  expect(next.data).toMatchObject({
    stopped: { id: first.entry.id, seconds: 3600 },
    entry: { taskId: task.id, endedAt: null, billable: true },
  });
  expect(await callOp(ctx(), "task.get", { id: task.num })).toMatchObject({
    status: "doing",
    timing: ["member"],
  });
  await callOp(ctx(member), "history.revert", {
    id: next.events?.[0] as string,
  });
  expect(await callOp(ctx(member), "time.status", {})).toMatchObject({
    entry: { id: first.entry.id },
  });
  expect(await callOp(ctx(), "task.get", { id: task.num })).toMatchObject({
    status: "todo",
    timing: [],
  });
  await expect(
    callOp(ctx(member), "time.start", {
      task: task.num,
      at: "2026-04-20T06:00:00Z",
    }),
  ).rejects.toThrow("after the start");
  await callOp(ctx(member), "time.start", {
    task: task.num,
    at: "2026-04-20T10:00:00Z",
  });
  await callOp(ctx(member), "task.status", { id: task.num, status: "done" });
  expect(await callOp(ctx(), "task.get", { id: task.num })).toMatchObject({
    time: { seconds: 7200, running: [], byActor: { member: 7200 } },
  });
});
it("restricts money and acting on behalf, including agent tokens and history", async () => {
  await expect(
    callOp(ctx(memberAgent), "time.add", {
      actor: owner.handle,
      date: "2026-04-13",
      duration: 60,
      project: "time-test",
    }),
  ).rejects.toThrow("another person's");
  const entry = await callOp(ctx(memberAgent), "time.add", {
    date: "2026-04-13",
    duration: "1,5h",
    project: "time-test",
  });
  expect(entry).toMatchObject({
    source: "agent",
    createdBy: memberAgent.id,
    actorId: member.id,
    seconds: 5400,
  });
  for (const actor of [member, memberAgent]) {
    expect(entry).not.toHaveProperty("rateCents");
    expect(
      await callOp(ctx(actor), "project.get", { slug: "time-test" }),
    ).not.toHaveProperty("hourlyRateCents");
    const history = await callOp(ctx(actor), "history.list", {
      entity: "time_entry",
      entityId: entry.id,
    });
    expect(history[0].after).not.toHaveProperty("rateCents");
  }
  expect(
    (
      await callOp(ctx(ownerAgent), "time.list", { actor: member.handle })
    ).entries.find((row) => row.id === entry.id),
  ).toMatchObject({ rateCents: 12000, amountCents: 18000 });
  const [event] = await callOp(ctx(), "history.list", { entityId: entry.id });
  await callOp(ctx(member), "history.revert", { id: event.id });
  expect(
    await database.db.query.timeEntry.findFirst({
      where: eq(schema.timeEntry.id, entry.id),
    }),
  ).toBeUndefined();
});
it("sets a cell without moving timers and reverts a split", async () => {
  await callOp(ctx(member), "time.start", {
    project: "time-test",
    at: "2026-04-14T07:00:00Z",
  });
  const timer = await callOp(ctx(member), "time.stop", {
    at: "2026-04-14T08:00:00Z",
  });
  const cell = { date: "2026-04-14", project: "time-test" };
  expect(
    await callOp(ctx(member), "time.set", { ...cell, duration: "1:30" }),
  ).toMatchObject({ seconds: 5400 });
  expect(
    await callOp(ctx(member), "time.week", { week: "2026-04-13" }),
  ).toMatchObject({ dayTotals: [0, 5400, 0, 0, 0, 0, 0] });
  expect(
    await callOp(ctx(member), "time.set", { ...cell, duration: 0 }),
  ).toMatchObject({ seconds: 3600 });
  const split = await invokeOpWithEvents(ctx(member), "time.split", {
    id: timer.id,
    at: "2026-04-14T07:30:00Z",
  });
  expect(split.data).toMatchObject({
    first: { seconds: 1800 },
    second: { seconds: 1800 },
  });
  await callOp(ctx(member), "history.revert", {
    id: split.events?.[0] as string,
  });
  const [saved] = (
    await callOp(ctx(member), "time.list", {
      actor: member.handle,
      from: cell.date,
      to: cell.date,
    })
  ).entries;
  expect(saved).toMatchObject({
    id: timer.id,
    startedAt: "2026-04-14T07:00:00.000Z",
    seconds: 3600,
  });
});
