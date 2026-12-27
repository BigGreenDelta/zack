import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { readAs } from "../src/acl/identity.ts";
import { projectPrefix } from "../src/db/schema-ours.ts";
import {
  createTestDb,
  enableTestAreas,
  hideProjects,
} from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  schema as s,
} from "../src/index.ts";
import { formatResult } from "../src/output.ts";
import {
  dmChannel,
  listRelayMessages,
  relayBacklog,
  resolveRelayTarget,
  sendRelayMessage,
} from "../src/relay.ts";
import { findTask, keyOf } from "../src/task-keys.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let member: Actor;
const ctx = (actor = owner): OpContext => ({
  db: database.db,
  actor,
  via: "ui",
  now: new Date("2026-10-01T10:00:00Z"),
  background: database.background,
});

beforeAll(async () => {
  database = await createTestDb();
  await enableTestAreas(database.db);
  await hideProjects(database.db);
  [owner, member] = await database.db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "Rae", handle: "rae" },
      { kind: "human", role: "member", name: "Max", handle: "max" },
    ])
    .returning();
}, 120000);
afterAll(() => database.close());

it("resolves old and new references only through visible tasks, including bulk reads", async () => {
  const c = ctx();
  const p = await callOp(c, "project.create", {
    name: "Station",
    slug: "station",
  });
  const loose = await callOp(c, "task.create", { title: "Check mailbox" });
  const task = await callOp(c, "task.create", {
    title: "Count tickets",
    project: p.slug,
  });
  await c.db.insert(projectPrefix).values({ projectId: p.id, prefix: "ST1" });
  expect(await keyOf(c.db, [task, loose, task])).toEqual([
    "ST1-1",
    `Z-${loose.num}`,
    "ST1-1",
  ]);
  expect(await keyOf(c.db, task)).toBe("ST1-1");
  expect((await findTask(c.db, "st1-1"))?.id).toBe(task.id);
  await callOp(c, "comment.add", { id: "St1-1", text: "Counted" });
  await callOp(c, "task.link", { id: loose.num, to: "st1-1", kind: "relates" });
  expect(await callOp(c, "task.get", { id: `z-${task.num}` })).toMatchObject({
    id: task.id,
  });
  expect(await callOp(c, "search", { query: "st1-1" })).toMatchObject({
    tasks: [{ num: task.num }],
  });
  expect(await resolveRelayTarget(c, { channel: "ST1-1" })).toMatchObject({
    channel: `task:${task.num}`,
  });
  expect(await callOp(c, "time.phrase", { text: "1h st1-1" })).toMatchObject({
    task: { num: task.num },
  });
  await c.db
    .update(projectPrefix)
    .set({ prefix: "ST2" })
    .where(eq(projectPrefix.projectId, p.id));
  expect(await keyOf(c.db, task)).toBe("ST2-1");
  for (const id of ["ST1-1", "st2-1", task.num]) {
    expect(await callOp(c, "task.get", { id })).toMatchObject({ id: task.id });
    await expect(callOp(ctx(member), "task.get", { id })).rejects.toMatchObject(
      { code: "not_found" },
    );
  }
  expect(await readAs(ctx(member), (db) => keyOf(db, task))).toBeUndefined();
});

it("keeps unresolved words in time descriptions and skips them to find a visible task", async () => {
  for (const [text, description] of [
    ["2h COVID-19 webinar", "COVID-19 webinar"],
    ["1h sprint-12 planning", "sprint-12 planning"],
    ["2h gestern Q4-2026 Planung", "Q4-2026 Planung"],
    ["1h Z99999-12 planning", "Z99999-12 planning"],
    ["2h Z-1-2 plan", "Z-1-2 plan"],
    ["1h issue-9999999999", "issue-9999999999"],
  ]) {
    expect(await callOp(ctx(), "time.phrase", { text })).toMatchObject({
      description,
      task: null,
    });
  }
  await project("training", "TRAIN");
  const lesson = await task("training", "Lesson");
  for (const description of ["feature/TRAIN-1", "https://x.test/TRAIN-1"]) {
    expect(
      await callOp(ctx(), "time.phrase", { text: `2h ${description}` }),
    ).toMatchObject({
      description,
      task: null,
    });
  }
  const other = await task("training", "Practice");
  for (const [text, description] of [
    ["2h TRAIN-1/TRAIN-2", "TRAIN-2"],
    ["2h (TRAIN-1)", ""],
  ]) {
    expect(await callOp(ctx(), "time.phrase", { text })).toMatchObject({
      description,
      task: { num: lesson.num },
    });
  }
  expect(
    await callOp(ctx(), "time.phrase", { text: `2h z-${other.num} TRAIN-1` }),
  ).toMatchObject({
    description: "TRAIN-1",
    task: { num: other.num },
  });
  const text = "1h COVID-19 train-1";
  expect(await callOp(ctx(member), "time.phrase", { text })).toMatchObject({
    description: "COVID-19 train-1",
    task: null,
  });
  expect(await callOp(ctx(), "time.phrase", { text })).toMatchObject({
    description: "COVID-19",
    task: { num: lesson.num },
  });
});

const project = (slug: string, prefix?: string, parent?: string) =>
  callOp(ctx(), "project.create", { slug, name: slug, prefix, parent });
const task = (project: string, title: string) =>
  callOp(ctx(), "task.create", { project, title });
const set = (slug: string, prefix: string | null) =>
  callOp(ctx(), "project.update", { slug, prefix });
const undo = (id: string) => callOp(ctx(), "history.revert", { id });

it("validates prefixes, suggests a free spelling, and previews only inheriting tasks", async () => {
  expect(
    await callOp(ctx(), "project.prefix", { name: "Home and life" }),
  ).toMatchObject({ suggested: "HOME" });
  expect(
    await callOp(ctx(), "project.prefix", { name: "Übung" }),
  ).toMatchObject({
    suggested: "UBUN",
  });
  for (const prefix of [
    "Z",
    "x",
    "1A",
    "A-B",
    "X_",
    "ABCDEFGHIJK",
    "AA ",
    "ÄB",
  ]) {
    await expect(project("invalid", prefix)).rejects.toMatchObject({
      code: "validation",
    });
  }
  await project("house");
  await project("garden", undefined, "house");
  await project("orchard", "A234567890", "house");
  const a = await task("garden", "Collect pots");
  const b = await task("house", "Restock tea");
  const c = await task("orchard", "Pick apples");
  expect(
    await callOp(ctx(), "project.prefix", { slug: "house", prefix: "home" }),
  ).toMatchObject({ prefix: "HOME", changes: 2, available: true });
  expect(await keyOf(ctx().db, [a, b, c])).toEqual([
    `Z-${a.num}`,
    `Z-${b.num}`,
    "A234567890-1",
  ]);
  expect(await set("house", "home")).toMatchObject({
    prefix: "HOME",
    effectivePrefix: "HOME",
  });
  expect(await keyOf(ctx().db, [a, b, c])).toEqual([
    "HOME-1",
    "HOME-2",
    "A234567890-1",
  ]);
  expect(await callOp(ctx(), "project.get", { slug: "garden" })).toMatchObject({
    prefix: null,
    effectivePrefix: "HOME",
  });
  expect(
    await callOp(ctx(), "project.prefix", { slug: "house", prefix: "HOME" }),
  ).toMatchObject({ changes: 0 });
  expect(
    await callOp(ctx(member), "project.prefix", { name: "Home" }),
  ).toMatchObject({ suggested: "HOME2" });
  await expect(project("duplicate", "hOmE")).rejects.toThrow(
    "This prefix is taken.",
  );
  await set("garden", "GA");
  expect(await keyOf(ctx().db, a)).toBe("GA-1");
  await set("garden", null);
  expect(await keyOf(ctx().db, a)).toBe("HOME-1");
  await set("house", null);
  expect(await keyOf(ctx().db, a)).toBe(`Z-${a.num}`);
  await expect(project("duplicate", "HOME")).rejects.toThrow(
    "This prefix is taken.",
  );
  await set("house", "HOME");
  expect(await keyOf(ctx().db, a)).toBe("HOME-1");
});

it("signals key changes for moves and prefix changes but not title edits", async () => {
  await project("river", "RIV");
  await project("bank", undefined, "river");
  const item = await task("river", "Check water");
  const bus = new EventBus();
  const c = { ...ctx(), bus };
  const changes: string[] = [];
  bus.subscribe((event) => {
    if (event.taskKeysChanged) changes.push(event.op);
  });
  await callOp(c, "task.update", { id: item.num, title: "Check level" });
  await callOp(c, "project.update", { slug: "river", prefix: "RIVER" });
  await callOp(c, "task.update", { id: item.num, project: "bank" });
  await callOp(c, "project.update", { slug: "bank", parent: null });
  expect(changes).toEqual(["project.update", "task.update", "project.update"]);
});

it("restores old keys on moves, including a whole subproject and undo of a rename", async () => {
  await project("north", "NO");
  await project("south", "SO");
  await project("shed", undefined, "north");
  const a = await task("shed", "Move the mower");
  const b = await task("south", "Fix the roof");
  await callOp(ctx(), "task.update", { id: "NO-1", project: "south" });
  expect(await keyOf(ctx().db, [a, b])).toEqual(["SO-2", "SO-1"]);
  await callOp(ctx(), "task.update", { id: "no-1", project: "shed" });
  expect(await keyOf(ctx().db, a)).toBe("NO-1");
  await callOp(ctx(), "project.update", { slug: "shed", parent: "south" });
  expect(await keyOf(ctx().db, a)).toBe("SO-2");
  await set("south", "SE");
  const [event] = await callOp(ctx(), "history.list", {
    project: "south",
    limit: 1,
  });
  expect(event).toMatchObject({
    op: "project.update",
    before: { prefix: "SO" },
    after: { prefix: "SE" },
  });
  expect(await keyOf(ctx().db, a)).toBe("SE-2");
  await undo(event.id);
  expect(await keyOf(ctx().db, a)).toBe("SO-2");
  for (const ref of ["SO-2", "se-2", "no-1", `Z-${a.num}`])
    expect((await findTask(ctx().db, ref))?.id).toBe(a.id);
  await expect(set("north", "SE")).rejects.toThrow("This prefix is taken.");
});

it("keeps reservations on archive, hard delete and undo", async () => {
  await project("archive", "AR");
  const a = await task("archive", "Keep invoices");
  await callOp(ctx(), "task.status", { id: "AR-1", status: "trash" });
  await callOp(ctx(), "project.archive", { slug: "archive" });
  expect(await keyOf(ctx().db, a)).toBe("AR-1");
  await callOp(ctx(), "project.restore", { slug: "archive" });
  const deleted = await callOp(ctx(), "task.delete", { id: "AR-1" });
  expect(await findTask(ctx().db, "AR-1")).toBeUndefined();
  const b = await task("archive", "Scan receipts");
  expect(await keyOf(ctx().db, b)).toBe("AR-2");
  await undo(deleted.eventId ?? "");
  const removed = await callOp(ctx(), "project.delete", {
    slug: "archive",
    content: "delete",
  });
  await expect(project("replacement", "AR")).rejects.toThrow(
    "This prefix is taken.",
  );
  await undo(removed.eventId ?? "");
  expect(await keyOf(ctx().db, [a, b])).toEqual(["AR-1", "AR-2"]);
});

it("requires project settings rights and conceals the prefix of a hidden parent", async () => {
  await project("hidden", "HUSH");
  await project("shared", undefined, "hidden");
  const t = await task("shared", "Read a book");
  await callOp(ctx(), "group.project", {
    group: "Everyone",
    project: "shared",
    level: "edit",
    openToEveryone: true,
  });
  await expect(
    callOp(ctx(member), "project.update", { slug: "shared", prefix: "NOPE" }),
  ).rejects.toMatchObject({ code: "forbidden" });
  expect(await readAs(ctx(member), (db) => keyOf(db, t))).toBe(`Z-${t.num}`);
  expect(
    await callOp(ctx(member), "project.get", { slug: "shared" }),
  ).toMatchObject({ prefix: null, effectivePrefix: null });
  expect(await keyOf(ctx().db, t)).toBe("HUSH-1");
  await expect(
    callOp(ctx(member), "task.get", { id: "HUSH-1" }),
  ).rejects.toMatchObject({ code: "not_found" });
});

it("puts display keys beside stable numbers on single tasks, lists and nested replies", async () => {
  await project("paper", "P2");
  const a = await task("paper", "Bind manuscript");
  const b = await task("paper", "Order paper");
  expect(a.key).toBe("P2-1");
  expect(b.key).toBe("P2-2");
  expect(await callOp(ctx(), "task.get", { id: a.num })).toMatchObject({
    num: a.num,
    key: "P2-1",
  });
  const rows = await callOp(ctx(), "task.list", { project: "paper" });
  expect(rows.map((row) => row.key).sort()).toEqual(["P2-1", "P2-2"]);
  expect(await callOp(ctx(), "search", { query: "P2-2" })).toMatchObject({
    tasks: [{ num: b.num, key: "P2-2" }],
  });
  expect(
    await callOp(ctx(), "time.phrase", { text: "30m P2-2" }),
  ).toMatchObject({ task: { num: b.num, key: "P2-2" } });
  expect(
    await callOp(ctx(), "task.update", {
      id: "p2-2",
      project: null,
      ...{ openToEveryone: true },
    }),
  ).toMatchObject({ num: b.num, key: `Z-${b.num}` });
  expect(await callOp(ctx(), "task.get", { id: "P2-2" })).toMatchObject({
    num: b.num,
    key: `Z-${b.num}`,
  });
  const [entry] = await callOp(ctx(), "history.list", {
    task: "P2-2",
    limit: 1,
  });
  expect(entry.after).not.toHaveProperty("key");
});

it("numbers imported proposals once, including approval and a limited inbox lookup", async () => {
  await project("library", "LB");
  await callOp(ctx(), "doc.import", {
    label: "Books",
    tasks: [
      { title: "Choose shelves", project: "library" },
      { title: "Label maps", project: "library" },
    ],
  });
  const [batch] = await callOp(ctx(), "doc.import_list", { limit: 1 });
  expect(batch.tasks.map((row) => row.key).sort()).toEqual(["LB-1", "LB-2"]);
  const limited: OpContext = {
    ...ctx(),
    tokenLimit: {
      only: "inbox",
      name: "Test",
      expiresAt: "2026-12-31T12:00:00Z",
    },
  };
  const approved = await callOp(ctx(), "task.approve", { id: "lb-1" });
  expect(approved).toMatchObject({ status: "todo", key: "LB-1" });
  await expect(
    callOp(limited, "task.get", { id: "LB-1" }),
  ).rejects.toMatchObject({ code: "forbidden" });
  await callOp(ctx(), "group.project", {
    group: "Everyone",
    project: "library",
    level: "edit",
    openToEveryone: true,
  });
  const assigned = await callOp(ctx(), "task.create", {
    title: "Check catalogue",
    project: "library",
    assignee: member.handle,
  });
  expect(assigned.key).toBe("LB-3");
  expect(
    await callOp({ ...limited, actor: member }, "task.get", { id: "lb-3" }),
  ).toMatchObject({ num: assigned.num, key: "LB-3" });
});

it("lets a project admin assign a prefix and undo an assignment or removal", async () => {
  const c = ctx(member);
  const p = await project("lab");
  await callOp(ctx(), "group.create", { name: "Editors" });
  await callOp(ctx(), "group.member", {
    group: "Editors",
    person: member.handle,
    member: true,
  });
  await callOp(ctx(), "group.project", {
    group: "Editors",
    project: p.slug,
    level: "admin",
  });
  const a = await task(p.slug, "Write manual");
  const change = (prefix: string | null) =>
    callOp(c, "project.update", { slug: p.slug, prefix });
  const revert = async () => {
    const [event] = await callOp(c, "history.list", {
      project: p.slug,
      limit: 1,
    });
    return callOp(c, "history.revert", { id: event.id });
  };
  await change("LAB");
  await revert();
  expect(await keyOf(ctx().db, a)).toBe(`Z-${a.num}`);
  expect(await callOp(c, "task.get", { id: "LAB-1" })).toMatchObject({
    num: a.num,
  });
  await change("LAB");
  await change(null);
  await revert();
  expect(await keyOf(ctx().db, a)).toBe("LAB-1");
  expect(
    await callOp(c, "project.create", {
      slug: "bench",
      name: "Bench",
      parent: p.slug,
      prefix: "BE",
    }),
  ).toMatchObject({ prefix: "BE" });
});

it("does not spend a parent's number during a simultaneous move and prefix change or its undo", async () => {
  await project("port", "PO");
  await project("lake", "LK");
  await project("island", undefined, "port");
  const t = await task("island", "Count birds");
  await callOp(ctx(), "project.update", {
    slug: "island",
    parent: "lake",
    prefix: "IS",
  });
  expect(await keyOf(ctx().db, t)).toBe("IS-1");
  const [event] = await callOp(ctx(), "history.list", {
    project: "island",
    limit: 1,
  });
  await undo(event.id);
  expect(await keyOf(ctx().db, t)).toBe("PO-1");
  expect((await task("lake", "Fix boat")).key).toBe("LK-1");
});

it("keeps numbered handles private and unresolved channels in rooms", async () => {
  const c = ctx();
  const [max] = await c.db
    .insert(s.actor)
    .values({ kind: "human", role: "member", name: "Max", handle: "max-2" })
    .returning();
  const check = async (to: string) => {
    expect(await sendRelayMessage(c, { to, body: "Private" })).toMatchObject({
      channel: dmChannel(owner.id, max.id),
      recipient: { id: max.id },
      task: null,
    });
  };
  await check("max-2");
  await project("maximum", "MAX");
  await task("maximum", "First");
  const second = await task("maximum", "Second");
  await check("max-2");
  await check(" MAX-2 ");
  await check("@max-2");
  await expect(
    sendRelayMessage(c, { channel: "MAX-99", body: "Private words" }),
  ).rejects.toMatchObject({ code: "not_found" });
  await expect(
    readAs(ctx(member), (db) =>
      resolveRelayTarget({ ...ctx(member), db }, { channel: "MAX-2" }),
    ),
  ).rejects.toMatchObject({ code: "not_found" });
  for (const [channel, expected] of [
    ["release-12", "room:release-12"],
    ["room:max-2", "room:max-2"],
    ["max-2", `task:${second.num}`],
  ]) {
    expect((await resolveRelayTarget(c, { channel })).channel).toBe(expected);
  }
  for (const change of [
    { disabledAt: c.now.toISOString() },
    { disabledAt: null, removedAt: c.now.toISOString() },
  ]) {
    await c.db.update(s.actor).set(change).where(eq(s.actor.id, max.id));
    if (change.handle) {
      // A renamed person still owns the old handle until they release it.
      await check("max-2");
      await callOp(ctx({ ...max, handle: change.handle }), "actor.mentions", {
        replace: { id: max.id, handle: change.handle },
      });
    }
    for (const to of ["max-2", "@max-2"]) {
      await expect(
        sendRelayMessage(c, { to, body: "Private words" }),
      ).rejects.toMatchObject({
        code: "not_found",
        hint: expect.stringMatching(/channel.*Z-12/),
      });
    }
  }
  expect(
    await c.db
      .select()
      .from(s.relayMessage)
      .where(eq(s.relayMessage.body, "Private words")),
  ).toHaveLength(0);
  // A renamed person keeps the old handle, so it still reaches them.
  await c.db
    .update(s.actor)
    .set({ removedAt: null, handle: "maxim" })
    .where(eq(s.actor.id, max.id));
  await check("max-2");
  await check("@max-2");
});

it("keeps keys after deletion only for readers of the moved task", async () => {
  await project("old", "OLD");
  await project("destination", "DEST");
  const moved = await task("old", "Move notes");
  await callOp(ctx(), "project.delete", {
    slug: "old",
    content: "move",
    target: "destination",
  });
  const lookup = (actor: Actor) =>
    callOp(ctx(actor), "task.get", { id: "OLD-1" });
  await expect(lookup(owner)).resolves.toMatchObject({ id: moved.id });
  await expect(lookup(member)).rejects.toMatchObject({ code: "not_found" });
  await callOp(ctx(), "group.project", {
    group: "Everyone",
    project: "destination",
    level: "edit",
    openToEveryone: true,
  });
  await expect(lookup(member)).resolves.toMatchObject({ id: moved.id });
});

it("renders current keys in work lists, blockers, search, time and relay while retaining stable inputs", async () => {
  await project("harbour", "PORT");
  const a = await task("harbour", "Load cargo");
  const b = await task("harbour", "Depart");
  await callOp(ctx(), "task.link", { id: a.num, to: b.num, kind: "blocks" });
  const row = await callOp(ctx(), "task.get", { id: `Z-${b.num}` });
  expect(row.blockedBy).toEqual([a.num]);
  expect(row.blockedByKeys).toEqual(["PORT-1"]);
  expect(row.links[0]).toMatchObject({
    fromKey: "PORT-1",
    toKey: "PORT-2",
    otherTitle: a.title,
  });
  const other = await callOp(ctx(), "task.get", { id: a.num });
  expect(other.links[0].otherTitle).toBe(b.title);
  const api = await callOp({ ...ctx(), via: "api" }, "task.get", { id: a.num });
  expect(api.links[0]).not.toHaveProperty("otherTitle");
  const text = formatResult("task.get", row);
  expect(text).toContain("PORT-2");
  expect(text).toContain("PORT-1");
  expect(text).not.toContain(`Z-${b.num}`);
  const result = await callOp(ctx(), "search", { query: "PORT-1" });
  expect(result.tasks[0].open).toBe("task.get PORT-1");
  expect(formatResult("search", result)).toContain("PORT-1");
  expect(
    await sendRelayMessage(ctx(), { channel: "PORT-1", body: "Check" }),
  ).toMatchObject({
    channel: `task:${a.num}`,
    taskKey: "PORT-1",
  });
  await callOp(ctx(), "time.add", {
    task: "PORT-1",
    start: "2026-09-29T07:00:00Z",
    end: "2026-09-29T08:00:00Z",
  });
  await set("harbour", "DOCK");
  const week = await callOp(ctx(), "time.week", { week: "2026-09-28" });
  expect(week.rows.find((row) => row.task?.num === a.num)?.task?.key).toBe(
    "DOCK-1",
  );
  const range = { from: "2026-09-29", to: "2026-09-29", tasks: ["PORT-1"] };
  const report = await callOp(ctx(), "time.report", {
    ...range,
    groupBy: ["task"],
  });
  expect(report.rows[0].key).toBe("DOCK-1");
  const csv = await callOp(ctx(), "time.export", {
    ...range,
    kind: "detailed",
    format: "csv",
  });
  expect(csv.text).toContain("DOCK-1");
  expect(
    JSON.stringify(
      await callOp(ctx(member), "search", { query: "Load cargo" }),
    ),
  ).not.toContain("DOCK-1");
});

it("formats only visible references on read and leaves history snapshots stable", async () => {
  await project("camp", "CAMP");
  const item = await task("camp", "Tent");
  const summary = `Scheduled Z-${item.num}.`;
  await ctx()
    .db.insert(s.event)
    .values({
      entity: "task",
      entityId: item.id,
      op: "sweep",
      at: ctx().now.toISOString(),
      summary,
      after: { num: item.num },
      changes: [],
      via: "system",
    });
  const history = await callOp(ctx(), "history.list", {});
  expect(history.find((row) => row.op === "sweep")).toMatchObject({
    summary: "Scheduled CAMP-1.",
    after: { num: item.num },
  });
  expect(
    JSON.stringify(await callOp(ctx(member), "history.list", {})),
  ).not.toContain("CAMP-1");
  expect(
    await ctx().db.query.event.findFirst({
      where: eq(s.event.summary, summary),
    }),
  ).toBeDefined();
});

it("keeps page slugs and resolves explicit, bare and pending wiki task keys for each reader", async () => {
  await project("volume", "CHAPTER");
  const one = await task("volume", "First chapter");
  const two = await task("volume", "Second chapter");
  await callOp(ctx(), "doc.create", {
    slug: "chapter-1",
    title: "Introduction",
  });
  const slug = "index-of-chapters";
  const bodyMd =
    "[[chapter-1]] [[task:CHAPTER-1]] [[Chapter-2|See here]] [[CHAPTER-3]] [[COVID-19]] See chapter-2.";
  await callOp(ctx(), "doc.create", { slug, title: "Contents", bodyMd });
  const three = await task("volume", "Third chapter");
  const page = await callOp(ctx(), "doc.get", { slug });
  expect(page.bodyMd).toBe(bodyMd);
  expect(page.taskRefs).toContainEqual({
    ref: "CHAPTER-2",
    key: "CHAPTER-2",
    num: two.num,
  });
  expect(page.links).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        targetKind: "doc",
        slug: "chapter-1",
        taskNum: null,
      }),
      expect.objectContaining({
        targetKind: "task",
        taskNum: one.num,
        taskKey: "CHAPTER-1",
      }),
      expect.objectContaining({
        targetKind: "task",
        taskNum: two.num,
        taskKey: "CHAPTER-2",
        label: "See here",
      }),
      expect.objectContaining({
        targetKind: "task",
        taskNum: three.num,
        taskKey: "CHAPTER-3",
      }),
      expect.objectContaining({
        targetKind: "doc",
        rawTarget: "covid-19",
        resolved: false,
      }),
    ]),
  );
  const hidden = await callOp(ctx(member), "doc.get", { slug });
  expect(hidden.links.some((l) => l.taskNum || l.taskKey)).toBe(false);
  expect(hidden.taskRefs).toBeUndefined();
});

it("only links readable comment references and preserves the author's text", async () => {
  await project("greenhouse", "GROW");
  const plant = await task("greenhouse", "Plant flowers");
  const thread = await callOp(ctx(), "task.create", { title: "Weekend plans" });
  const text = `grow-1 Z-${plant.num} COVID-19 @GROW-1 https://example.test/GROW-1`;
  await callOp(ctx(), "comment.add", { id: thread.num, text });
  const read = async (actor: Actor) => {
    const [comment] = await callOp(ctx(actor), "comment.list", {
      id: thread.num,
    });
    const { comments } = await callOp(ctx(actor), "task.get", {
      id: thread.num,
    });
    expect(comment.body).toBe(text);
    expect(comments[0].taskRefs).toEqual(comment.taskRefs);
    return comment.taskRefs;
  };
  expect(await read(owner)).toEqual([
    { ref: "grow-1", num: plant.num, key: "GROW-1" },
    { ref: `Z-${plant.num}`, num: plant.num, key: "GROW-1" },
  ]);
  expect(await read(member)).toBeUndefined();
});

it("resolves relay references separately for the sender and each reader", async () => {
  await project("apple-farm", "APPLE");
  const { num } = await task("apple-farm", "Pick apples");
  const channel = "room:fruit";
  const body = `APPLE-1 Z-${num} UTF-8 COVID-19 ISO-9001 @max-2 gpt-6`;
  const sent = await sendRelayMessage(ctx(), { channel, body });
  expect(sent.taskRefs).toEqual([
    { ref: "APPLE-1", num, key: "APPLE-1" },
    { ref: `Z-${num}`, num, key: "APPLE-1" },
  ]);
  const reply = await sendRelayMessage(ctx(member), { channel, body });
  expect(reply.taskRefs).toBeUndefined();
  for (const actor of [owner, member]) {
    await readAs(ctx(actor), async (db) => {
      const reader = { ...ctx(actor), db };
      const { messages } = await listRelayMessages(reader, { channel });
      const stream = await relayBacklog(reader, { channel, since: sent.id });
      for (const message of [...messages, ...stream]) {
        expect(message.body).toBe(body);
        expect(message.taskRefs).toEqual(
          actor === owner ? sent.taskRefs : undefined,
        );
      }
      expect(messages).toHaveLength(2);
      expect(stream).toHaveLength(1);
    });
  }
});
