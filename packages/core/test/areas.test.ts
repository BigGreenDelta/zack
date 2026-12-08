import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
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
    Object.fromEntries(areaIds.map((id) => [id, true])),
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
