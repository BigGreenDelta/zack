import { sql } from "drizzle-orm";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import { waitingCards, waitingCount } from "../src/inbox-cards.ts";
import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  schema,
} from "../src/index.ts";

const at = (hours: number) =>
  new Date(Date.parse("2026-12-20T23:30:00Z") + hours * 3600000);
let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let other: Actor;
let agent: Actor;
const ctx = (actor = owner, hours = 0): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now: at(hours),
  tz: "Europe/Berlin",
  background: database.background,
});
beforeEach(async () => {
  database = await createTestDb();
  [owner, other] = await database.db
    .insert(schema.actor)
    .values([
      { kind: "human", role: "owner", handle: "lea", name: "Lea" },
      { kind: "human", handle: "tom", name: "Tom" },
    ])
    .returning();
  [agent] = await database.db
    .insert(schema.actor)
    .values({
      kind: "agent",
      handle: "helper",
      name: "Helper",
      ownerId: owner.id,
    })
    .returning();
}, 30000);
afterEach(async () => {
  await database.close();
});

const assigned = async () => {
  const task = await callOp(ctx(other), "task.create", {
    title: "Inspect the release",
    assignee: owner.handle,
  });
  const [item] = await callOp(ctx(), "inbox.list", {});
  expect(item).toMatchObject({ task: task.num, role: "blocker" });
  return { task, id: item.id };
};
const snooze = (id: string) =>
  callOp(ctx(), "inbox.clear", { id, snoozeUntil: at(6).toISOString() });
const finish = (id: number, hour: number, actor = agent) =>
  callOp(ctx(actor, hour), "task.status", {
    id,
    status: "done",
    note: "Verified the release.",
  });

it("reports local overdue dates, counts a blocked task once, and preserves or resets manual health", async () => {
  const { slug } = await callOp(ctx(), "project.create", {
    name: "Launch",
    tier: "firma",
  });
  const get = () => callOp(ctx(), "project.get", { slug });
  await expect(get()).resolves.toMatchObject({
    health: "on_track",
    healthSource: "auto",
    blockedCount: 0,
    overdueCount: 0,
  });
  const one = await callOp(ctx(), "task.create", {
    title: "Design",
    project: slug,
    dueOn: "2026-12-20",
  });
  const two = await callOp(ctx(), "task.create", {
    title: "Ship",
    project: slug,
    dueOn: "2026-12-21",
    plannedOn: "2026-12-18",
  });
  await callOp(ctx(), "task.link", {
    id: one.num,
    to: two.num,
    kind: "blocks",
  });
  await callOp(ctx(), "task.block", {
    id: two.num,
    text: "Waiting for design",
  });
  await expect(get()).resolves.toMatchObject({
    health: "at_risk",
    blockedCount: 1,
    overdueCount: 1,
  });
  await callOp(ctx(), "task.update", { id: two.num, dueOn: "2026-12-19" });
  const expected = {
    health: "off_track",
    healthSource: "auto",
    blockedCount: 1,
    overdueCount: 2,
  };
  expect((await callOp(ctx(), "project.list", {}))[0]).toMatchObject(expected);
  expect((await callOp(ctx(), "prime", {})).projects[0]).toMatchObject(
    expected,
  );
  await callOp(ctx(), "project.status", { slug, health: "on_track" });
  await callOp(ctx(), "project.status", { project: slug, text: "Approved" });
  await expect(get()).resolves.toMatchObject({
    health: "on_track",
    healthSource: "manual",
    overdueCount: 2,
  });
  await expect(
    callOp(ctx(), "project.status", { slug, health: null }),
  ).resolves.toMatchObject({ ...expected, statusText: "Approved" });
  await expect(callOp(ctx(), "project.status", { slug })).rejects.toMatchObject(
    { code: "validation" },
  );
  await finish(one.num, 1, owner);
  await callOp(ctx(), "task.unblock", { id: two.num });
  await expect(get()).resolves.toMatchObject({
    health: "at_risk",
    blockedCount: 0,
    overdueCount: 1,
  });
});

it("snoozes only the recipient's item, broadcasts privately, expires at the boundary, and still clears normally", async () => {
  const { id } = await assigned();
  const bus = new EventBus();
  const listener = vi.fn();
  bus.subscribe(listener);
  const input = { id, snoozeUntil: at(6).toISOString() };
  await expect(callOp(ctx(other), "inbox.clear", input)).rejects.toMatchObject({
    code: "not_found",
  });
  await expect(
    callOp(ctx(), "inbox.clear", { id, snoozeUntil: at(0).toISOString() }),
  ).rejects.toMatchObject({ code: "validation" });
  await expect(
    callOp({ ...ctx(), bus }, "inbox.clear", input),
  ).resolves.toMatchObject({ snoozedUntil: at(6), clearedAt: null });
  expect(listener).toHaveBeenCalledWith(
    expect.objectContaining({ entity: "inbox_item", id, audience: [owner.id] }),
  );
  expect(await callOp(ctx(), "inbox.list", {})).toEqual([]);
  const rows = await callOp(ctx(), "inbox.list", { includeSnoozed: true });
  expect(rows[0]).toMatchObject({ id, snoozedUntil: input.snoozeUntil });
  expect(waitingCards(rows, at(5))).toEqual([]);
  expect(waitingCount(rows, at(5))).toBe(0);
  expect((await callOp(ctx(), "prime", {})).pulse.waitingOnYou).toBe(0);
  const expired = await callOp(ctx(owner, 6), "inbox.list", {});
  expect(waitingCount(expired, at(6))).toBe(1);
  expect((await callOp(ctx(owner, 6), "prime", {})).pulse.waitingOnYou).toBe(1);
  await callOp(ctx(owner, 6), "inbox.clear", {
    id,
    snoozeUntil: at(12).toISOString(),
  });
  await callOp(ctx(owner, 6), "inbox.clear", { id, snoozeUntil: null });
  expect(await callOp(ctx(owner, 6), "inbox.list", {})).toHaveLength(1);
  await expect(
    callOp(ctx(owner, 6), "inbox.clear", { id }),
  ).resolves.toMatchObject({
    snoozedUntil: null,
    clearedAt: expect.any(String),
  });
});

it("wakes the original row on comments, task updates and manual unblock", async () => {
  const { task, id } = await assigned();
  const wake = async (action: () => Promise<unknown>) => {
    await snooze(id);
    await action();
    expect(await callOp(ctx(), "inbox.list", {})).toContainEqual(
      expect.objectContaining({ id, snoozedUntil: null }),
    );
  };
  await wake(() =>
    callOp(ctx(other), "comment.add", {
      id: task.num,
      text: "Check the latest build.",
    }),
  );
  await wake(() =>
    callOp(ctx(other), "task.update", { id: task.num, priority: "high" }),
  );
  await callOp(ctx(), "task.block", { id: task.num, text: "Waiting for logs" });
  await wake(() => callOp(ctx(), "task.unblock", { id: task.num }));
});

it("wakes only after the final blocker, attributes completions to the writer, and keeps personal work private", async () => {
  const { task, id } = await assigned();
  const { slug } = await callOp(ctx(), "project.create", {
    name: "Release",
    tier: "firma",
  });
  const a = await callOp(ctx(), "task.create", {
    title: "Build",
    project: slug,
  });
  const b = await callOp(ctx(), "task.create", {
    title: "Verify",
    project: slug,
  });
  const secret = await callOp(ctx(other), "task.create", {
    title: "Private appointment",
  });
  const hidden = await callOp(ctx(other), "task.create", {
    title: "Private follow-up",
  });
  for (const [from, to] of [
    [a, task],
    [b, task],
    [b, hidden],
  ])
    await callOp(ctx(), "task.link", {
      id: from.num,
      to: to.num,
      kind: "blocks",
    });
  await snooze(id);
  await finish(a.num, 1, owner);
  expect(await callOp(ctx(owner, 1), "inbox.list", {})).toEqual([]);
  expect((await callOp(ctx(owner, 1), "prime", {})).pulse.unblocked).toEqual(
    [],
  );
  await finish(b.num, 2);
  await finish(secret.num, 3);
  const inbox = await callOp(ctx(owner, 4), "inbox.list", {});
  expect(inbox).toContainEqual(
    expect.objectContaining({ id, snoozedUntil: null }),
  );
  const { pulse } = await callOp(ctx(owner, 4), "prime", { since: "last" });
  expect(pulse).toEqual({
    since: at(-20).toISOString(),
    completedByAgents: [
      {
        ref: `Z-${b.num}`,
        key: `Z-${b.num}`,
        num: b.num,
        title: b.title,
        project: slug,
        byHandle: agent.handle,
        byName: agent.name,
        doneAt: at(2).toISOString(),
      },
    ],
    unblocked: [
      {
        ref: `Z-${task.num}`,
        key: `Z-${task.num}`,
        num: task.num,
        title: task.title,
        project: null,
        unblockedAt: at(2).toISOString(),
      },
    ],
    waitingOnYou: waitingCount(inbox, at(4)),
    projectHealth: { onTrack: 1, atRisk: 0, offTrack: 0 },
  });
  const later = await callOp(ctx(owner, 4), "prime", {
    since: at(3).toISOString(),
  });
  expect(later.pulse).toMatchObject({
    since: at(3).toISOString(),
    completedByAgents: [],
    unblocked: [],
  });
  const theirs = await callOp(ctx(other, 4), "prime", {});
  expect(theirs.pulse.completedByAgents.map((t) => t.num)).toContain(
    secret.num,
  );
  expect(theirs.pulse.unblocked.map((t) => t.num)).toContain(hidden.num);
});

it("resets snooze when a request is answered, leaving the answered item in history", async () => {
  const request = await callOp(ctx(agent), "request.ask", {
    activity: "Prepare the release",
    blocker: "Choose a date",
    question: "When should we ship?",
    options: ["Monday", "Tuesday"],
    recommended: "Monday",
    reason: "The team is ready.",
    fallback: "Wait until Tuesday.",
    deadline: at(1).toISOString(),
  });
  const [row] = await callOp(ctx(), "inbox.list", {});
  expect(row.requestId).toBe(request.id);
  await snooze(row.id);
  await callOp(ctx(), "request.answer", { id: request.id, reply: "Monday" });
  expect(await callOp(ctx(), "inbox.list", { cleared: true })).toContainEqual(
    expect.objectContaining({
      id: row.id,
      snoozedUntil: null,
      clearedAt: expect.any(String),
    }),
  );
});

it("counts manual and automatic health only for active projects and caps the pulse at ten recent completions", async () => {
  const [steady, risk, late] = await database.db
    .insert(schema.project)
    .values([
      { slug: "steady", name: "Steady", tier: "firma" },
      { slug: "risk", name: "Risk", tier: "firma", health: "at_risk" },
      { slug: "late", name: "Late", tier: "firma" },
      {
        slug: "past",
        name: "Past",
        tier: "firma",
        archivedAt: at(-1).toISOString(),
      },
      {
        slug: "sleeping",
        name: "Sleeping",
        tier: "firma",
        dormantAt: at(-1).toISOString(),
      },
    ])
    .returning();
  await database.db.insert(schema.task).values(
    ["Supplier", "Invoice"].map((title) => ({
      title,
      projectId: late.id,
      creatorId: owner.id,
      status: "todo" as const,
      blocker: "Document pending",
    })),
  );
  const work = await database.db
    .insert(schema.task)
    .values(
      Array.from({ length: 12 }, (_, i) => ({
        title: `Deliver ${i}`,
        creatorId: owner.id,
        projectId: steady.id,
        status: "todo" as const,
      })),
    )
    .returning();
  for (const [i, row] of work.entries()) await finish(row.num, i);
  const { projects, pulse } = await callOp(ctx(owner, 12), "prime", {});
  expect(projects.find((p) => p.slug === risk.slug)).toMatchObject({
    health: "at_risk",
    healthSource: "manual",
  });
  expect(pulse.projectHealth).toEqual({ onTrack: 1, atRisk: 1, offTrack: 1 });
  expect(pulse.completedByAgents.map((t) => t.num)).toEqual(
    work
      .slice(2)
      .reverse()
      .map((t) => t.num),
  );
  expect(
    (await callOp(ctx(owner, 36), "prime", {})).pulse.completedByAgents,
  ).toEqual([]);
});

it("does not count snoozed overflow cards on an inclusive page", async () => {
  const { id, task } = await assigned();
  // A mention is a card of its own beside the assignment.
  await callOp(ctx(other), "comment.add", {
    id: task.num,
    text: `@${owner.handle} read the notes first`,
  });
  const all = await callOp(ctx(), "inbox.list", {});
  expect(all).toHaveLength(2);
  for (const item of all) await snooze(item.id);
  const page = await callOp(ctx(), "inbox.list", {
    limit: 1,
    includeSnoozed: true,
  });
  expect(page).toHaveLength(1);
  expect(waitingCount(page, at(1))).toBe(0);
  await callOp(ctx(), "inbox.clear", { id, snoozeUntil: null });
  const active = await callOp(ctx(), "inbox.list", {
    limit: 1,
    includeSnoozed: true,
  });
  expect(waitingCount(active, at(1))).toBe(1);
});

it("omits a private projectless dependency's completion from my pulse", async () => {
  const { task } = await assigned();
  const hidden = await callOp(ctx(other), "task.create", { title: "Personal" });
  await callOp(ctx(other), "task.link", {
    id: hidden.num,
    to: task.num,
    kind: "blocks",
  });
  await finish(hidden.num, 1, other);
  expect((await callOp(ctx(owner, 2), "prime", {})).pulse.unblocked).toEqual(
    [],
  );
});

it("snoozes and wakes a complete draft burst in a single call each", async () => {
  await callOp(ctx(), "agent.autonomy", { preset: "approval" });
  for (const title of ["Book train tickets", "Confirm the venue"])
    await callOp(ctx(agent), "task.create", {
      title,
      assignee: owner.handle,
      confirmed: true,
    });
  const inbox = () => callOp(ctx(), "inbox.list", {});
  const rows = await inbox();
  expect(rows).toHaveLength(2);
  expect(rows[0].card).toMatch(/^burst:/);
  expect(rows[1].card).toBe(rows[0].card);
  expect(rows[1].taskId).not.toBe(rows[0].taskId);
  const card = { id: rows[0].id, ids: [rows[1].id] };
  await callOp(ctx(), "inbox.clear", {
    ...card,
    snoozeUntil: at(6).toISOString(),
  });
  expect(await inbox()).toEqual([]);
  await callOp(ctx(), "inbox.clear", { ...card, snoozeUntil: null });
  expect(await inbox()).toEqual(rows);
});

it("pages large bursts into cards that can each snooze and wake atomically", async () => {
  await callOp(ctx(), "agent.autonomy", { preset: "approval" });
  const { db } = database;
  const drafts = await db
    .insert(schema.task)
    .values(
      Array.from({ length: 560 }, (_, i) => ({
        creatorId: agent.id,
        assigneeId: owner.id,
        status: "draft" as const,
        title: `Draft ${i}`,
      })),
    )
    .returning({ id: schema.task.id });
  await db.insert(schema.inboxItem).values(
    drafts.map(({ id }) => ({
      actorId: owner.id,
      taskId: id,
      kind: "draft" as const,
      createdAt: at(0).toISOString(),
    })),
  );
  const page = (cursor?: string) =>
    callOp(ctx(), "inbox.list", { limit: 1, cursor });
  const first = await page();
  const second = await page(first[0].card);
  expect([first.length, second.length]).toEqual([500, 60]);
  expect(new Set([...first, ...second].map((row) => row.id)).size).toBe(560);
  const [id, ...ids] = second.map((row) => row.id);
  await callOp(ctx(), "inbox.clear", {
    id,
    ids,
    snoozeUntil: at(6).toISOString(),
  });
  expect(await callOp(ctx(), "inbox.list", {})).toHaveLength(500);
  await callOp(ctx(), "inbox.clear", { id, ids, snoozeUntil: null });
  expect(await page(first[0].card)).toEqual(second);
});

it("updates only named rows and rolls back the full card on failure", async () => {
  const { task, id } = await assigned();
  const { db } = database;
  const second = await callOp(ctx(), "task.create", { title: "Second task" });
  const [sibling, mention, history, foreign] = await db
    .insert(schema.inboxItem)
    .values([
      { kind: "mention", taskId: second.id, actorId: owner.id },
      { kind: "mention", taskId: task.id, actorId: owner.id },
      {
        kind: "mention",
        taskId: task.id,
        actorId: owner.id,
        clearedAt: at(0).toISOString(),
      },
      { kind: "mention", taskId: task.id, actorId: other.id },
    ])
    .returning();
  const state = async () =>
    Object.fromEntries(
      (await db.select().from(schema.inboxItem)).map((row) => [
        row.id,
        row.snoozedUntil,
      ]),
    );
  const set = (snoozeUntil: string | null, extra: string[] = []) =>
    callOp(ctx(), "inbox.clear", {
      id,
      ids: [id, sibling.id, sibling.id, history.id, ...extra],
      snoozeUntil,
    });
  const until = at(6).toISOString();
  await expect(set(until, [foreign.id])).rejects.toMatchObject({
    code: "not_found",
  });
  expect(await state()).toMatchObject({ [id]: null, [sibling.id]: null });
  await set(until);
  expect(await state()).toMatchObject({
    [id]: at(6),
    [sibling.id]: at(6),
    [mention.id]: null,
    [history.id]: null,
    [foreign.id]: null,
  });
  await snooze(mention.id);
  await expect(set(null, [foreign.id])).rejects.toMatchObject({
    code: "not_found",
  });
  expect(await state()).toMatchObject({ [id]: at(6), [sibling.id]: at(6) });
  await set(null);
  expect(await state()).toMatchObject({
    [id]: null,
    [sibling.id]: null,
    [mention.id]: at(6),
  });
  // Reject the assignment after its sibling has been updated.
  await db.execute(sql`alter table inbox_item add constraint reject_snooze
    check (kind <> 'assigned' or snoozed_until is null)`);
  await expect(set(until)).rejects.toThrow();
  expect(await state()).toMatchObject({ [id]: null, [sibling.id]: null });
});

it.each(["trash", "unlink"])(
  "wakes only when the last open blocker goes away by %s",
  async (action) => {
    const { task, id } = await assigned();
    const bodies: string[] = [];
    const jobs: Promise<void>[] = [];
    const sender: OpContext = {
      ...ctx(other),
      background: (job) => jobs.push(job),
      push: {
        publicKey: "test",
        origin: "https://zack.example.test",
        send: async (_, payload) => {
          bodies.push(JSON.parse(payload).notification.body);
          return 201;
        },
      },
    };
    await database.db.insert(schema.pushSubscription).values({
      actorId: owner.id,
      endpoint: "https://fcm.googleapis.com/test",
      device: "phone",
      auth: "test",
      p256dh: "test",
    });
    const remove = async (title: string) => {
      const blocker = await callOp(sender, "task.create", { title });
      const link = { id: blocker.num, to: task.num, kind: "blocks" as const };
      await callOp(sender, "task.link", link);
      return async () => {
        if (action === "trash")
          await callOp(sender, "task.status", {
            id: blocker.num,
            status: "trash",
          });
        else {
          await callOp(sender, "task.unlink", { ...link, dryRun: true });
          expect(await callOp(ctx(), "inbox.list", {})).toEqual([]);
          await callOp(sender, "task.unlink", link);
        }
      };
    };
    const first = await remove("First"),
      last = await remove("Last");
    await snooze(id);
    await first();
    expect(await callOp(ctx(), "inbox.list", {})).toEqual([]);
    await Promise.all(jobs);
    expect(bodies).toEqual([]);
    await last();
    await Promise.all(jobs);
    expect(bodies).toEqual([`Z-${task.num} · ${task.title}`]);
    expect(await callOp(ctx(), "inbox.list", {})).toContainEqual(
      expect.objectContaining({ id, snoozedUntil: null }),
    );
  },
);

it.each(["trash", "unlink"])(
  "signals the waiting agent once after %s",
  async (action) => {
    const task = await callOp(ctx(), "task.create", {
      title: "Waiting",
      assignee: agent.handle,
    });
    const blocker = await callOp(ctx(), "task.create", { title: "Blocker" });
    const link = { id: blocker.num, to: task.num, kind: "blocks" as const };
    await callOp(ctx(), "task.link", link);
    if (action === "trash")
      await callOp(ctx(), "task.status", { id: blocker.num, status: "trash" });
    else await callOp(ctx(), "task.unlink", link);
    const signals = await database.db.select().from(schema.agentSignal);
    expect(
      signals.filter(
        (s) =>
          s.kind === "blocker" &&
          s.taskId === task.id &&
          s.agentId === agent.id,
      ),
    ).toHaveLength(1);
  },
);
