import { and, eq, isNull } from "drizzle-orm";
import { afterEach, beforeEach, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";

const start = new Date("2026-12-08T09:00:00Z");
const day = (count: number) => new Date(+start + count * 86_400_000);
let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let member: Actor;
let helper: Actor;

const as = (
  actor = owner,
  now = start,
  more: Partial<OpContext> = {},
): OpContext => ({
  db: database.db,
  actor,
  via: "ui",
  now,
  tz: "Europe/Berlin",
  ...more,
});
const agentOf = async (handle: string, person: Actor) => {
  await callOp(as(person), "agent.create", { handle });
  const [row] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, handle));
  return row;
};
const never = (value: boolean, now = start, ctx = as(owner, now)) =>
  callOp(ctx, "task.expiry", { never: value });
const sweep = (now: Date) =>
  callOp(as(owner, now, { via: "system" }), "sweep", {});
const at = (value: string | null) => value && new Date(value);
const task = (num: number) => callOp(as(), "task.get", { id: num });
const cards = () =>
  database.db
    .select()
    .from(schema.inboxItem)
    .where(
      and(
        eq(schema.inboxItem.kind, "expiry"),
        isNull(schema.inboxItem.clearedAt),
      ),
    );
/** A backlog task, an agent's note for itself and its proposal to another person. */
async function three(now: Date) {
  const backlog = await callOp(as(owner, now), "task.create", {
    title: "Repaint the stands",
    status: "backlog",
  });
  const note = await callOp(as(helper, now, { via: "mcp" }), "task.create", {
    title: "Sort the cable list",
  });
  const proposal = await callOp(
    as(helper, now, { via: "mcp" }),
    "task.create",
    { title: "Order new cases", assignee: member.handle },
  );
  expect([backlog.status, note.status, proposal.status]).toEqual([
    "backlog",
    "draft",
    "draft",
  ]);
  return { backlog, note, proposal };
}
const statuses = async (made: Awaited<ReturnType<typeof three>>) => ({
  backlog: (await task(made.backlog.num)).status,
  note: (await task(made.note.num)).status,
  proposal: (await task(made.proposal.num)).status,
});
const all = { backlog: "backlog", note: "draft", proposal: "draft" };

beforeEach(async () => {
  database = await createTestDb();
  const [first, second] = await database.db
    .insert(schema.user)
    .values([
      { id: "mara", name: "Mara", email: "mara@example.test" },
      { id: "toni", name: "Toni", email: "toni@example.test" },
    ])
    .returning();
  owner = await provisionActor(database.db, first);
  member = await provisionActor(database.db, second);
  helper = await agentOf("takt", owner);
}, 30_000);
afterEach(() => database.close());

it("lets tasks end as before where nobody changed it", async () => {
  const made = await three(start);
  expect(at(made.backlog.expiresAt)).toEqual(day(7));
  expect(at(made.note.expiresAt)).toEqual(day(7));
  expect(await callOp(as(), "me", {})).not.toHaveProperty("tasksNeverExpire");

  await sweep(day(8));
  expect(await statuses(made)).toEqual({ ...all, note: "trash" });
  expect(await cards()).toMatchObject([{ taskId: made.backlog.id }]);
  await callOp(as(owner, day(8)), "task.extend", { id: made.backlog.num });
  expect(await cards()).toEqual([]);

  await sweep(day(15));
  expect(await statuses(made)).toEqual({
    backlog: "backlog",
    note: "trash",
    proposal: "trash",
  });
  await sweep(day(16));
  await sweep(day(23));
  expect((await task(made.backlog.num)).status).toBe("trash");
});

it("keeps drafts and backlog tasks of a year ago and makes no card", async () => {
  const made = await three(day(-365));
  expect(await never(true)).toEqual({ never: true });
  for (const days of [0, 1, 30, 365])
    expect(await sweep(day(days))).toMatchObject({ notified: 0, trashed: 0 });
  expect(await statuses(made)).toEqual(all);
  expect(await cards()).toEqual([]);

  // Nothing that is made or moved later gets a date either.
  const later = await three(day(2));
  await callOp(as(owner, day(3)), "todo.plan", {
    id: later.backlog.num,
    on: "2026-12-12",
  });
  await callOp(as(owner, day(3)), "todo.plan", {
    id: later.backlog.num,
    on: null,
  });
  for (const { num } of [...Object.values(made), ...Object.values(later)])
    expect((await task(num)).expiresAt).toBeNull();
});

it("clears an open card, also one that an undo brings back", async () => {
  const made = await three(day(-20));
  await sweep(day(-8));
  expect(await cards()).toHaveLength(1);
  await sweep(day(-1));
  expect((await task(made.backlog.num)).status).toBe("trash");
  const [trashed] = await callOp(as(), "history.list", {
    task: made.backlog.num,
  });

  const other = await callOp(as(owner, day(-10)), "task.create", {
    title: "Label the lamps",
    status: "backlog",
  });
  await sweep(day(-1));
  expect(await cards()).toMatchObject([{ taskId: other.id }]);
  await never(true);
  expect(await cards()).toEqual([]);

  await callOp(as(), "history.revert", { id: trashed.id });
  expect(await task(made.backlog.num)).toMatchObject({
    status: "backlog",
    expiresAt: null,
  });
  await sweep(day(1));
  expect(await cards()).toEqual([]);
  expect((await task(made.backlog.num)).status).toBe("backlog");
});

it("still moves stale and due tasks", async () => {
  const stale = await callOp(as(owner, day(-3)), "task.create", {
    title: "Charge the radios",
  });
  const due = await callOp(as(), "task.create", {
    title: "Send the rider",
    status: "backlog",
    dueOn: "2026-12-09",
  });
  await never(true);
  expect(await sweep(start)).toMatchObject({ backlogged: 1, scheduled: 1 });
  expect(await task(stale.num)).toMatchObject({
    status: "backlog",
    expiresAt: null,
  });
  expect((await task(due.num)).status).toBe("todo");
});

it("gives everything a full new period once tasks expire again", async () => {
  const made = await three(day(-365));
  const dated = await callOp(as(), "task.create", {
    title: "Book the truck",
    status: "backlog",
    dueOn: "2027-06-01",
  });
  await never(true);
  await never(false, day(10));
  expect(at((await task(made.backlog.num)).expiresAt)).toEqual(day(17));
  expect((await task(dated.num)).expiresAt).toBeNull();

  expect(await sweep(day(10))).toMatchObject({ notified: 0, trashed: 0 });
  await sweep(new Date(+day(17) - 1000));
  expect(await statuses(made)).toEqual(all);
  expect(await cards()).toEqual([]);

  await sweep(new Date(+day(17) + 1000));
  expect(await statuses(made)).toEqual({ ...all, note: "trash" });
  expect(await cards()).toMatchObject([{ taskId: made.backlog.id }]);
  await sweep(new Date(+day(24) - 1000));
  expect(await statuses(made)).toEqual({ ...all, note: "trash" });
  await sweep(new Date(+day(24) + 2000));
  expect(await statuses(made)).toEqual({
    backlog: "trash",
    note: "trash",
    proposal: "trash",
  });
  expect((await task(dated.num)).status).toBe("backlog");
});

it("is changed only by a workspace owner in person", async () => {
  const refused = { code: "forbidden" };
  for (const ctx of [
    as(member),
    as(helper, start, { via: "mcp" }),
    as(helper),
    as(owner, start, { proposed: true }),
    as(owner, start, { connectionId: crypto.randomUUID() }),
  ])
    await expect(never(true, start, ctx)).rejects.toMatchObject(refused);
  expect(await callOp(as(), "me", {})).not.toHaveProperty("tasksNeverExpire");

  await never(true);
  const [entry] = await callOp(as(), "history.list", {
    entity: "workspace_settings",
  });
  expect(entry).toMatchObject({
    op: "task.expiry",
    before: { tasksNeverExpire: false },
    after: { tasksNeverExpire: true },
  });
  for (const actor of [member, helper]) {
    expect(await callOp(as(actor), "me", {})).toMatchObject({
      tasksNeverExpire: true,
    });
    await expect(
      callOp(as(actor), "history.revert", { id: entry.id }),
    ).rejects.toMatchObject(refused);
  }
  // Nothing changed: no second entry.
  await never(true);
  const entries = () =>
    callOp(as(), "history.list", { entity: "workspace_settings" });
  expect(await entries()).toHaveLength(1);
  await callOp(as(), "history.revert", { id: entry.id });
  expect(await callOp(as(), "me", {})).not.toHaveProperty("tasksNeverExpire");
  await expect(
    callOp(as(), "history.revert", { id: entry.id }),
  ).rejects.toMatchObject({ code: "conflict" });
});

it("says that there is nothing to extend", async () => {
  const { backlog } = await three(start);
  await never(true);
  await expect(
    callOp(as(), "task.extend", { id: backlog.num }),
  ).rejects.toMatchObject({
    code: "conflict",
    message: "Tasks never expire here, so there is nothing to extend.",
  });
});
