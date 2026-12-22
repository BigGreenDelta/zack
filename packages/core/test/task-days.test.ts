import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  type OpOutput,
  provisionActor,
  schema,
} from "../src/index.ts";

const today = "2026-12-08";
const friday = "2026-12-11";
let database: Awaited<ReturnType<typeof createTestDb>>;
let toni: Actor;
let jonas: Actor;
let agent: Actor;
type Task = OpOutput<"task.create">;
const as = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now: new Date(`${today}T09:00:00Z`),
  tz: "Europe/Berlin",
});

beforeAll(async () => {
  database = await createTestDb();
  const [first, second] = await database.db
    .insert(schema.user)
    .values([
      { id: "toni", name: "Toni Hartwig", email: "toni@example.test" },
      { id: "jonas", name: "Jonas Weber", email: "jonas@example.test" },
    ])
    .returning();
  toni = await provisionActor(database.db, first);
  jonas = await provisionActor(database.db, second);
  await callOp(as(jonas), "agent.create", { handle: "codex-jonas" });
  agent = (await database.db.select().from(schema.actor)).find(
    (row) => row.handle === "codex-jonas",
  ) as Actor;
}, 30_000);
afterAll(() => database?.close());

it("plans new work for its due day, an explicit day and undated work as told", async () => {
  const plan = async (input: { dueOn?: string; plannedOn?: string }) =>
    (
      await callOp(as(toni), "task.create", {
        title: `Work ${JSON.stringify(input)}`,
        ...input,
      })
    ).plannedOn;
  expect(await plan({})).toBe(today);
  expect(await plan({ dueOn: today })).toBe(today);
  expect(await plan({ dueOn: "2026-12-01" })).toBe(today);
  expect(await plan({ dueOn: friday })).toBe(friday);
  expect(await plan({ dueOn: friday, plannedOn: "2026-12-09" })).toBe(
    "2026-12-09",
  );
});

it("keeps the due day when a draft is accepted or board work is handed out", async () => {
  // A colleague's agent proposes: a draft, accepted by the person it is for.
  const draft = await callOp(as(agent), "task.create", {
    title: "Send the offer",
    assignee: toni.handle,
    dueOn: friday,
  });
  expect(draft).toMatchObject({ status: "draft", plannedOn: null });
  expect(
    await callOp(as(toni), "task.approve", { id: draft.num }),
  ).toMatchObject({ status: "todo", plannedOn: friday });

  const board = await callOp(as(toni), "task.create", {
    title: "Book the room",
    assignee: null,
    dueOn: friday,
  });
  expect(
    await callOp(as(toni), "task.assign", {
      id: board.num,
      assignee: jonas.handle,
    }),
  ).toMatchObject({ plannedOn: friday });
});

it("still puts work on today when a person moves it there", async () => {
  const later = await callOp(as(toni), "task.create", {
    title: "Tax return",
    dueOn: "2026-12-31",
    status: "backlog",
  });
  expect(
    await callOp(as(toni), "task.status", { id: later.num, status: "todo" }),
  ).toMatchObject({ plannedOn: today });
});

it("names the open tasks a link says a task waits for, and filters by them", async () => {
  const create = (title: string, priority: "mid" | "high") =>
    callOp(as(toni), "task.create", {
      title,
      priority,
      assignee: jonas.handle,
    });
  const first = await create("Write the contract", "mid");
  const second = await create("Sign the contract", "high");
  await callOp(as(toni), "task.link", {
    id: first.num,
    to: second.num,
    kind: "blocks",
  });
  const card = async (input = {}) =>
    (
      await callOp(as(jonas), "task.list", {
        assignee: jonas.handle,
        ...input,
      })
    ).find((row) => row.num === second.num);
  expect(await card()).toMatchObject({ blocker: null, blockedBy: [first.num] });
  expect(await card({ blocked: true })).toBeDefined();
  expect(await card({ blocked: false })).toBeUndefined();
  // High priority, but not next while it waits.
  expect((await callOp(as(jonas), "task.next", {}))?.num).not.toBe(second.num);
  expect(await callOp(as(jonas), "task.get", { id: second.num })).toMatchObject(
    { blockedBy: [first.num] },
  );

  await callOp(as(jonas), "task.status", { id: first.num, status: "done" });
  expect(await card({ blocked: false })).not.toHaveProperty("blockedBy");
  expect((await callOp(as(jonas), "task.next", {}))?.num).toBe(second.num);
});

it("reads typed dates while Zeit is off", async () => {
  await callOp(as(toni), "area.set", { area: "time", enabled: false });
  const read = await callOp(as(jonas), "time.parse", { text: "Freitag" });
  expect(read.match?.date).toBe(friday);
  await expect(callOp(as(jonas), "time.settings", {})).rejects.toMatchObject({
    code: "area_disabled",
  });
});

it("tells a person, not an agent, whether the server can read notes with AI", async () => {
  vi.stubEnv("ZACK_AI_API_KEY", "");
  vi.stubEnv("ANTHROPIC_API_KEY", "");
  vi.stubEnv("OPENROUTER_API_KEY", "");
  expect(await callOp(as(toni), "me", {})).toMatchObject({ ai: false });
  vi.stubEnv("ZACK_AI_API_KEY", "sk-ant-test");
  expect(await callOp(as(toni), "me", {})).toMatchObject({ ai: true });
  expect(await callOp(as(agent), "me", {})).not.toHaveProperty("ai");
  vi.unstubAllEnvs();
});

it("refuses a link that closes a circle, and a circle from before hides nothing", async () => {
  const [a, b, c, after] = await Promise.all(
    ["Lights", "Sound", "Stage", "Rehearsal"].map((title) =>
      callOp(as(toni), "task.create", { title: `Circle: ${title}` }),
    ),
  );
  const link = (from: Task, to: Task) =>
    callOp(as(toni), "task.link", { id: from.num, to: to.num, kind: "blocks" });
  await link(a, b);
  await link(b, c);
  await link(c, after);
  await expect(link(c, a)).rejects.toMatchObject({
    code: "conflict",
    message: expect.stringContaining(
      `Z-${c.num} → Z-${a.num} → Z-${b.num} → Z-${c.num}`,
    ),
    hint: expect.stringContaining("task.unlink"),
  });
  // A live workspace can hold one from before the check, or from an undo.
  await database.db
    .insert(schema.taskLink)
    .values({ fromId: c.id, toId: a.id, kind: "blocks", createdBy: toni.id });
  const free = async () =>
    (await callOp(as(toni), "task.list", { mine: true, blocked: false })).map(
      (row) => row.num,
    );
  expect(await free()).toEqual(expect.arrayContaining([a.num, b.num, c.num]));
  // What waits outside the circle still waits.
  expect(await free()).not.toContain(after.num);
  // A finished task closes no circle.
  await callOp(as(toni), "task.status", { id: a.num, status: "done" });
  await callOp(as(toni), "task.unlink", {
    id: b.num,
    to: c.num,
    kind: "blocks",
  });
  await expect(link(b, a)).resolves.toBeDefined();
});

it("puts an accepted backlog task on its due day, by the server's own rule", async () => {
  const task = await callOp(as(jonas), "task.create", {
    title: "Call the venue",
    assignee: toni.handle,
    dueOn: friday,
    status: "backlog",
  });
  await expect(
    callOp(as(jonas), "task.approve", { id: task.num }),
  ).rejects.toMatchObject({ code: "conflict" });
  expect(
    await callOp(as(toni), "task.approve", { id: task.num }),
  ).toMatchObject({ status: "todo", plannedOn: friday });
});
