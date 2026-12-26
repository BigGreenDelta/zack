import { afterAll, beforeAll, beforeEach, expect, it } from "vitest";
import { createTestDb, hideProjects } from "../src/db/testing.ts";
import {
  type Actor,
  browserOnly,
  callOp,
  manifest,
  type OpContext,
  type OpInput,
  type OpName,
  schema as s,
} from "../src/index.ts";
import { groupedMcpManifest } from "../src/mcp.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let editor: Actor;
let project: string;
let number = 0;
const op = <N extends OpName>(
  name: N,
  input: OpInput<N>,
  extra: Partial<OpContext> = {},
) =>
  callOp(
    {
      db: database.db,
      actor: owner,
      now: new Date(),
      via: "ui",
      background: database.background,
      ...extra,
    },
    name,
    input,
  );
const layout = async (extra: Partial<OpContext> = {}) =>
  (await op("project.list", {}, extra)).find((p) => p.slug === project);
const epic = { name: "Epic", choices: ["Design", "Launch"] };
const group = (
  field: OpInput<"field.group">["field"] = epic,
  extra?: Partial<OpContext>,
) => op("field.group", { project, field }, extra);
const undo = async () =>
  op("history.revert", {
    id: (await op("history.list", { project, limit: 1 }))[0].id,
  });

beforeAll(async () => {
  database = await createTestDb();
  await hideProjects(database.db);
  [owner, editor] = await database.db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "May", handle: "may" },
      { kind: "human", name: "Leo", handle: "leo" },
    ])
    .returning();
}, 180_000);
afterAll(async () => database.close());
beforeEach(async () => {
  project = `garden-${++number}`;
  await op("project.create", { slug: project, name: project });
});

it("creates and groups in one undoable action and leaves agent tools alone", async () => {
  const { field } = await group();
  expect((await layout())?.grouping).toEqual({ fieldId: field, progress: [] });
  expect(await layout({ via: "mcp" })).not.toHaveProperty("grouping");
  expect(browserOnly.has("field.group")).toBe(true);
  expect(
    groupedMcpManifest(manifest).some((o) => o.name === "field.group"),
  ).toBe(false);
  await expect(group(null, { via: "api" })).rejects.toMatchObject({
    code: "forbidden",
  });
  await undo();
  expect(await op("field.list", { project })).toEqual([]);
  expect((await layout())?.grouping).toBeUndefined();
});

it("needs Admin and a live choice field of this project", async () => {
  await op("group.project", {
    group: "Everyone",
    project,
    level: "edit",
    openToEveryone: true,
  } as OpInput<"group.project">);
  await expect(group(epic, { actor: editor })).rejects.toMatchObject({
    code: "forbidden",
  });
  const text = await op("field.add", { project, name: "Notes", kind: "text" });
  await expect(group(text.id)).rejects.toThrow(/choice field/);
  const { field } = await group();
  expect((await layout({ actor: editor }))?.grouping?.fieldId).toBe(field);
  await op("field.archive", { project, field: "Epic" });
  expect((await layout())?.grouping).toBeUndefined();
  await expect(group(field)).rejects.toThrow(/choice field/);
  await op("field.restore", { project, field: "Epic" });
  await op("field.update", { project, field: "Epic", newName: "Feature" });
  expect((await layout())?.grouping?.fieldId).toBe(field);
  await group(null);
  expect((await layout())?.grouping).toBeUndefined();
  await undo();
  expect((await layout())?.grouping?.fieldId).toBe(field);
});

it("includes child choices and completed Sales, excludes trash and other field kinds", async () => {
  await group();
  const child = `${project}-child`;
  await op("project.create", { slug: child, name: child, parent: project });
  const own = await op("field.add", {
    project: child,
    kind: "choice",
    ...epic,
  });
  await expect(group(own.id)).rejects.toThrow(/choice field/);
  const { num } = await op("task.create", {
    title: "First",
    project: child,
    side: "sales",
    customFields: { Epic: "Design" },
  });
  await op("task.status", { id: num, status: "done" });
  await op("task.create", {
    title: "Second",
    project,
    customFields: { Epic: "Design" },
  });
  await op("task.create", { title: "Third", project });
  const other = `${project}-other`;
  await op("project.create", { slug: other, name: other, parent: project });
  await op("field.add", { project: other, name: "Epic", kind: "text" });
  await op("task.create", {
    title: "Fourth",
    project: other,
    customFields: { Epic: "Design" },
  });
  expect(await layout()).toMatchObject({
    hasSales: true,
    grouping: {
      progress: expect.arrayContaining([
        { choice: "Design", done: 1, total: 2 },
        { choice: null, done: 0, total: 2 },
      ]),
    },
  });
  await op("task.status", { id: num, status: "trash" });
  const after = await layout();
  expect(after?.hasSales).toBeUndefined();
  expect(after?.grouping?.progress).toContainEqual({
    choice: "Design",
    done: 0,
    total: 1,
  });
});

it("restores the active grouping with a deleted project", async () => {
  const { field } = await group();
  const other = await op("field.add", {
    project,
    name: "Track",
    kind: "choice",
    choices: ["Music"],
  });
  await group(other.id);
  expect((await layout())?.grouping?.fieldId).toBe(other.id);
  await undo();
  expect((await layout())?.grouping?.fieldId).toBe(field);
  const removed = await op("project.delete", {
    slug: project,
    content: "delete",
  });
  await op("history.revert", { id: removed.eventId ?? "" });
  expect((await layout())?.grouping?.fieldId).toBe(field);
});
