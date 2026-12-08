import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { createAction, decideAction } from "../src/agent/session.ts";
import { defaultAreas } from "../src/areas.ts";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  areaIds,
  callOp,
  EventBus,
  invokeOpWithEvents,
  manifest,
  namespaceArea,
  type OpContext,
  provisionActor,
  readAreas,
  schema,
  visibleManifest,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let member: Actor;
const ctx = (actor = owner): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now: new Date("2026-12-08T12:00Z"),
});
beforeAll(async () => {
  database = await createTestDb();
  const [first, second] = await database.db
    .insert(schema.user)
    .values([
      { id: "owner", name: "Owner", email: "owner@example.test" },
      { id: "member", name: "Member", email: "member@example.test" },
    ])
    .returning();
  expect(await readAreas(database.db)).toEqual(
    Object.fromEntries(
      areaIds.map((id) => [
        id,
        !["privat", "meetings", "hub", "profile"].includes(id),
      ]),
    ),
  );
  vi.stubEnv("ZACK_DEFAULT_AREAS", "time, wiki, unrecognized");
  try {
    owner = await provisionActor(database.db, first);
  } finally {
    vi.unstubAllEnvs();
  }
  member = await provisionActor(database.db, second);
}, 30_000);
afterAll(async () => database?.close());

it("classifies every namespace", () => {
  expect(manifest.filter(({ name }) => !namespaceArea(name))).toEqual([]);
});

it("starts with Wiki unless the host supplies a default", () => {
  expect(defaultAreas(undefined)).toEqual(["wiki"]);
  expect(defaultAreas("")).toEqual([]);
  expect(defaultAreas("time, ideas")).toEqual(["time", "ideas"]);
});

it("applies creation defaults once and keeps the core available", async () => {
  const areas = await readAreas(database.db);
  expect(areaIds.filter((area) => areas[area])).toEqual(["time", "wiki"]);
  expect(visibleManifest(manifest, areas).map(({ name }) => name)).toContain(
    "task.create",
  );
  expect(
    visibleManifest(manifest, areas).map(({ name }) => name),
  ).not.toContain("idea.create");
  await expect(
    callOp(ctx(), "task.create", { title: "Core task" }),
  ).resolves.toMatchObject({ title: "Core task" });
});

it("blocks area reads and writes, preserves data, and restricts switching and undo to owners", async () => {
  const project = await callOp(ctx(), "project.create", {
    name: "Test Project",
    tier: "firma",
  });
  const doc = await callOp(ctx(), "doc.create", {
    slug: "notes",
    title: "Workspace notes",
    bodyMd: "## Notes",
  });
  const task = await callOp(ctx(), "task.create", {
    title: "Track me",
    project: project.slug,
  });
  await callOp(ctx(), "time.add", {
    task: task.num,
    date: "2026-12-07",
    duration: 30,
    description: "Test work",
  });
  const disabled = { code: "area_disabled" };
  const bus = new EventBus();
  const listener = vi.fn();
  bus.subscribe(listener);
  await expect(
    callOp(ctx(member), "area.set", { area: "wiki", enabled: false }),
  ).rejects.toMatchObject({ code: "forbidden" });
  const wiki = await invokeOpWithEvents({ ...ctx(), bus }, "area.set", {
    area: "wiki",
    enabled: false,
  });
  await expect(
    callOp(ctx(), "doc.get", { slug: "notes" }),
  ).rejects.toMatchObject(disabled);
  await expect(
    callOp(ctx(), "doc.update", { slug: "notes", title: "Changed" }),
  ).rejects.toMatchObject(disabled);
  await expect(
    callOp(ctx(), "docs.get", { name: "skill/wiki" }),
  ).rejects.toMatchObject(disabled);
  const codeGuide = (
    await callOp(ctx(), "docs.get", { name: "skill/code-mode" })
  ).markdown;
  expect(codeGuide).not.toMatch(/zack\.doc\.(get|update)/);
  expect(codeGuide).toContain("zack.task.update");
  const search = await callOp(ctx(), "search", { query: "Workspace notes" });
  expect(search.docs).toEqual([]);
  expect(listener).toHaveBeenCalledWith(
    expect.objectContaining({ entity: "workspace_area" }),
  );
  const time = await invokeOpWithEvents(ctx(), "area.set", {
    area: "time",
    enabled: false,
  });
  expect(await callOp(ctx(), "task.get", { id: task.num })).toMatchObject({
    trackedSeconds: 0,
  });
  expect(
    (await callOp(ctx(), "docs.get", { name: "operations" })).markdown,
  ).not.toContain("## time.add");
  expect(
    await database.db.query.doc.findFirst({ where: eq(schema.doc.id, doc.id) }),
  ).toMatchObject({ bodyMd: "## Notes" });
  const wikiEvent = wiki.events?.[0];
  const timeEvent = time.events?.[0];
  if (!wikiEvent || !timeEvent) throw new Error("Missing area audit event");
  await expect(
    callOp(ctx(member), "history.revert", { id: wikiEvent }),
  ).rejects.toMatchObject({ code: "forbidden" });
  await callOp(ctx(), "history.revert", { id: wikiEvent });
  await callOp(ctx(), "history.revert", { id: timeEvent });
  expect(await callOp(ctx(), "doc.get", { slug: "notes" })).toMatchObject({
    bodyMd: "## Notes",
  });
  expect(await callOp(ctx(), "task.get", { id: task.num })).toMatchObject({
    trackedSeconds: 1800,
  });
});

it("keeps running timers visible on a switch and on history undo", async () => {
  await callOp(ctx(), "area.set", { area: "time", enabled: false });
  const enable = await invokeOpWithEvents(ctx(), "area.set", {
    area: "time",
    enabled: true,
  });
  const event = enable.events?.[0];
  if (!event) throw new Error("Missing area event");
  const project = await callOp(ctx(), "project.create", {
    name: "Timer project",
    tier: "firma",
  });
  await callOp(ctx(), "time.start", {
    project: project.slug,
    description: "Test timer",
  });
  const blocked = {
    code: "conflict",
    message: expect.stringContaining(`@${owner.handle}`),
  };
  try {
    await expect(
      callOp(ctx(), "area.set", { area: "time", enabled: false }),
    ).rejects.toMatchObject(blocked);
    await expect(
      callOp(ctx(), "history.revert", { id: event }),
    ).rejects.toMatchObject(blocked);
  } finally {
    await callOp(
      { ...ctx(), now: new Date(+ctx().now + 60_000) },
      "time.stop",
      {},
    );
  }
  await callOp(ctx(), "history.revert", { id: event });
  expect((await readAreas(database.db)).time).toBe(false);
  await callOp(ctx(), "area.set", { area: "time", enabled: true });
});

it("keeps Slack approvals pending while their operation is unavailable", async () => {
  await callOp(ctx(), "area.set", { area: "slack", enabled: true });
  const action = await createAction(database.db, {
    kind: "propose",
    actorId: owner.id,
    op: "idea.create",
    input: { title: "Pending idea" },
    label: "Create idea",
  });
  try {
    expect(
      await decideAction({ db: database.db }, action.id, owner, true, "slack"),
    ).toMatchObject({
      status: "forbidden",
      message: expect.stringContaining(
        "Ideen ist in diesem Workspace ausgeschaltet",
      ),
    });
    expect(
      await database.db.query.agentAction.findFirst({
        where: eq(schema.agentAction.id, action.id),
      }),
    ).toMatchObject({ status: "pending", decidedAt: null });
    await callOp(ctx(), "area.set", { area: "ideas", enabled: true });
    expect(
      await decideAction({ db: database.db }, action.id, owner, true, "slack"),
    ).toMatchObject({ status: "done" });
  } finally {
    await callOp(ctx(), "area.set", { area: "slack", enabled: false });
    await callOp(ctx(), "area.set", { area: "ideas", enabled: false });
  }
});

it("hides idea nodes from Asse and preserves hidden assignments during member removal", async () => {
  await callOp(ctx(), "area.set", { area: "asse", enabled: true });
  await callOp(ctx(), "area.set", { area: "ideas", enabled: true });
  const project = await callOp(ctx(), "project.create", {
    name: "Portfolio project",
    tier: "firma",
  });
  const idea = await callOp(ctx(), "idea.create", {
    title: "Hidden idea",
    owner: member.handle,
  });
  const link = {
    from: `project:${project.slug}`,
    to: `idea:${idea.id}`,
    label: "Connected",
  };
  await callOp(ctx(), "link.add", link);
  await callOp(ctx(), "area.set", { area: "ideas", enabled: false });
  const map = await callOp(ctx(), "asset.map", {});
  expect(map.nodes.some(({ id }) => id === link.to)).toBe(false);
  expect(map.edges.some(({ to }) => to === link.to)).toBe(false);
  await expect(
    callOp(ctx(), "link.add", { ...link, label: "New" }),
  ).rejects.toMatchObject({ code: "area_disabled" });
  await callOp(ctx(), "area.set", { area: "asse", enabled: false });
  const routine = await callOp(ctx(), "routine.create", {
    title: "Core routine",
    project: project.slug,
    assignee: member.handle,
    time: "09:00",
    weekdays: [1],
  });
  await callOp(ctx(), "person.remove", {
    handle: member.handle,
    assignee: owner.handle,
  });
  expect(
    await database.db.query.actor.findFirst({
      where: eq(schema.actor.id, member.id),
    }),
  ).toMatchObject({ removedAt: expect.any(String) });
  expect(
    await database.db.query.idea.findFirst({
      where: eq(schema.idea.id, idea.id),
    }),
  ).toMatchObject({ ownerId: member.id });
  expect(
    await database.db.query.routine.findFirst({
      where: eq(schema.routine.id, routine.id),
    }),
  ).toMatchObject({ assigneeId: owner.id });
});

it("keeps time reports available without exposing runs", async () => {
  const report = {
    from: "2026-12-07",
    to: "2026-12-08",
    groupBy: "day",
  } as const;
  await expect(callOp(ctx(), "time.report", report)).resolves.toHaveProperty(
    "totals",
  );
  await expect(
    callOp(ctx(), "time.report", { ...report, includeAgentRuns: true }),
  ).rejects.toMatchObject({ code: "area_disabled" });
});

it("keeps ordinary request operations when runner tools are disabled", async () => {
  const entries = visibleManifest(manifest, await readAreas(database.db)).map(
    ({ name }) => name,
  );
  expect(entries).toEqual(
    expect.arrayContaining(["request.ask", "request.answer", "request.wait"]),
  );
  expect(entries).not.toContain("request.handoff");
  await expect(
    callOp(ctx(), "request.list", { handoffs: true }),
  ).rejects.toMatchObject({ code: "area_disabled" });
  await callOp(ctx(), "agent.create", { handle: "request-test-agent" });
  const [agent] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "request-test-agent"));
  const approval = {
    payload: { kind: "delete", target: "Draft", values: [] },
    deadline: "2026-12-08T12:15:00Z",
  } as const;
  const ask = (kind: "delete" | "run-task") =>
    callOp(ctx(agent), "request.approval", {
      ...approval,
      payload: {
        ...approval.payload,
        kind,
        values: [{ name: "id", value: "draft" }],
      },
    });
  await expect(ask("delete")).resolves.toMatchObject({ state: "pending" });
  await expect(ask("run-task")).rejects.toMatchObject({
    code: "area_disabled",
  });
  const brief = await callOp(ctx(agent), "prime", {});
  expect(brief.actionPolicy).toHaveProperty("delete", "approval");
  expect(brief.actionPolicy).not.toHaveProperty("run-task");
});
