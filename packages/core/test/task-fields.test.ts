import { eq } from "drizzle-orm";
import { afterAll, beforeAll, beforeEach, expect, it } from "vitest";
import { taskField, taskFieldValue } from "../src/db/schema-ours.ts";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  EventBus,
  type LiveEvent,
  type OpContext,
  type OpInput,
  type OpName,
  schema as s,
} from "../src/index.ts";
import { formatResult } from "../src/output.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let agent: Actor;
let number = 0;
let project: string;
const at = new Date("2026-12-25T09:00:00Z");
const ctx = (actor = owner, extra: Partial<OpContext> = {}): OpContext => ({
  db: database.db,
  actor,
  now: at,
  via: "api",
  background: database.background,
  ...extra,
});
const op = <N extends OpName>(name: N, input: OpInput<N>, actor = owner) =>
  callOp(ctx(actor), name, input);
const task = (title: string, customFields?: Record<string, unknown>) =>
  op("task.create", {
    title,
    project,
    ...(customFields && { customFields }),
  } as OpInput<"task.create">);
const fields = async (num: number) =>
  (await op("task.get", { id: num })).customFields;
const titles = async (input: OpInput<"task.list">) =>
  (await op("task.list", { project, ...input })).map(({ title }) => title);

beforeAll(async () => {
  database = await createTestDb();
  [owner] = await database.db
    .insert(s.actor)
    .values({ kind: "human", role: "owner", name: "Mara", handle: "mara" })
    .returning();
  [agent] = await database.db
    .insert(s.actor)
    .values({
      kind: "agent",
      name: "Pip",
      handle: "pip",
      ownerId: owner.id,
    })
    .returning();
}, 30_000);
afterAll(async () => database.close());
beforeEach(async () => {
  project = `orchard-${++number}`;
  await op("project.create", { slug: project, name: project, tier: "firma" });
});

async function standardFields(slug = project) {
  await op("field.add", { project: slug, name: "Customer", kind: "text" });
  await op("field.add", { project: slug, name: "Estimate", kind: "number" });
  await op("field.add", { project: slug, name: "Review on", kind: "date" });
  await op("field.add", {
    project: slug,
    name: "Season",
    kind: "choice",
    choices: ["Spring", "Summer", "Winter"],
  });
  await op("field.add", { project: slug, name: "Signed", kind: "checkbox" });
}

it("sets a value of every kind, shows empty fields and clears them", async () => {
  await standardFields();
  const { num } = await task("Plant pears", {
    customer: "  Pear Farm ",
    Estimate: "2.50",
    "Review on": "2027-03-31",
    Season: "summer",
    Signed: true,
  });
  expect(await fields(num)).toEqual({
    Customer: "Pear Farm",
    Estimate: 2.5,
    "Review on": "2027-03-31",
    Season: "Summer",
    Signed: true,
  });
  await op("task.update", {
    id: num,
    customFields: { Customer: null, Signed: false, Estimate: 0 },
  });
  expect(await fields(num)).toEqual({
    Customer: null,
    Estimate: 0,
    "Review on": "2027-03-31",
    Season: "Summer",
    Signed: false,
  });
  expect((await op("task.list", { project }))[0].customFields).toEqual({
    Estimate: 0,
    "Review on": "2027-03-31",
    Season: "Summer",
  });
  expect(formatResult("task.get", await op("task.get", { id: num }))).toContain(
    "Fields: Customer: not set · Estimate: 0",
  );
});

it("leaves tasks without fields as they were", async () => {
  const { num } = await task("Plain");
  expect(await op("task.get", { id: num })).not.toHaveProperty("customFields");
  const other = await op("task.create", { title: "No project" });
  await expect(
    op("task.update", { id: other.num, customFields: { Customer: "x" } }),
  ).rejects.toThrow("Only a task in a project has custom fields.");
});

it("refuses a wrong value with a message that says what to send", async () => {
  await standardFields();
  const { num } = await task("Check values");
  const set = (customFields: Record<string, string | number | boolean>) =>
    op("task.update", { id: num, customFields }, agent);
  await expect(set({ Season: "Autumn" })).rejects.toThrow(
    '"Autumn" is not a choice of Season. Choose one of: Spring, Summer, Winter.',
  );
  await expect(set({ Estimate: "soon" })).rejects.toThrow("takes a number");
  await expect(set({ Estimate: true })).rejects.toThrow("takes a number");
  await expect(set({ "Review on": "31.03.2027" })).rejects.toThrow(
    "takes a calendar date",
  );
  await expect(set({ Signed: "maybe" })).rejects.toThrow("true or false");
  await expect(set({ Customer: "x".repeat(501) })).rejects.toThrow("501/500");
  await expect(set({ Custmer: "x" })).rejects.toThrow(
    `Project ${project} has no field "Custmer". Its fields: Customer, Estimate, Review on, Season, Signed.`,
  );
  await expect(task("Never created", { Season: "Autumn" })).rejects.toThrow(
    "is not a choice",
  );
  expect(await titles({})).toEqual(["Check values"]);
});

it("lets an agent add, set, filter and archive a field", async () => {
  await op(
    "field.add",
    { project, name: "Risk", kind: "choice", choices: ["Low", "High"] },
    agent,
  );
  const draft = await op(
    "task.create",
    { title: "Prune", project, customFields: { Risk: "High" } },
    agent,
  );
  expect(draft.status).toBe("draft");
  const found = await op(
    "task.list",
    { project, customFields: { risk: "high" } },
    agent,
  );
  expect(found.map(({ num }) => num)).toEqual([draft.num]);
  // Like tags: another person's task takes the value without a suggestion.
  const { num } = await task("Water");
  const changed = await op(
    "task.update",
    { id: num, customFields: { Risk: "Low" } },
    agent,
  );
  expect(changed.suggestion).toBeNull();
  await expect(
    callOp(
      ctx(agent, { scopes: ["zack:read", "zack:work"] }),
      "field.archive",
      {
        project,
        field: "Risk",
      },
    ),
  ).rejects.toMatchObject({ code: "forbidden" });
  await op("field.archive", { project, field: "Risk" }, agent);
  expect(await op("field.list", { project })).toEqual([]);
});

it("filters by value, range and absence, and sorts by a field", async () => {
  await standardFields();
  await task("a", { Estimate: 10, Season: "Winter", Customer: "North Farm" });
  await task("b", { Estimate: 9, Season: "Spring", "Review on": "2027-01-10" });
  await task("c", { Signed: true, "Review on": "2027-02-10" });
  const by = (customFields: OpInput<"task.list">["customFields"]) =>
    titles({ customFields });
  expect(await by({ Season: "Winter" })).toEqual(["a"]);
  expect(await by({ Customer: "farm" })).toEqual(["a"]);
  expect(await by({ Signed: true })).toEqual(["c"]);
  expect(await by({ Signed: false })).toEqual(["a", "b"]);
  expect(await by({ Season: null })).toEqual(["c"]);
  expect(await by({ Estimate: { from: 9.5 } })).toEqual(["a"]);
  expect(await by({ Estimate: { from: 9, to: 10 } })).toEqual(["a", "b"]);
  expect(await by({ "Review on": { to: "2027-01-31" } })).toEqual(["b"]);
  expect(await by({ Season: "Winter", Signed: true })).toEqual([]);
  expect(await titles({ sortField: "Estimate" })).toEqual(["b", "a", "c"]);
  expect(await titles({ sortField: "Estimate", descending: true })).toEqual([
    "a",
    "b",
    "c",
  ]);
  // Choices follow their own order, not the alphabet.
  await op("field.update", {
    project,
    field: "Season",
    choices: ["Winter", "Spring", "Summer"],
  });
  expect(await titles({ sortField: "season" })).toEqual(["a", "b", "c"]);
  expect(await titles({ sortField: "Estimate", limit: 1, offset: 1 })).toEqual([
    "a",
  ]);
  await expect(by({ Season: "Autumn" })).rejects.toThrow("Choose one of");
  await expect(by({ Colour: "red" })).rejects.toThrow(
    `No field "Colour" in project ${project}. Fields: Customer`,
  );
  await expect(by({ Season: { from: "a" } })).rejects.toThrow("one value");
  await expect(titles({ descending: true })).rejects.toThrow("sortField");
});

it("filters across projects that use one name for different kinds", async () => {
  await op("field.add", { project, name: "Size", kind: "number" });
  await task("number", { Size: 5 });
  const child = `${project}-child`;
  await op("project.create", {
    slug: child,
    name: "Child",
    tier: "firma",
    parent: project,
  });
  await op("field.add", {
    project: child,
    name: "size",
    kind: "choice",
    choices: ["S", "L"],
  });
  await op("task.create", {
    title: "choice",
    project: child,
    customFields: { Size: "L" },
  });
  expect(
    await titles({ subprojects: true, customFields: { Size: "L" } }),
  ).toEqual(["choice"]);
  expect(
    await titles({ subprojects: true, customFields: { Size: 5 } }),
  ).toEqual(["number"]);
  expect(await titles({ subprojects: true, sortField: "Size" })).toEqual([
    "choice",
    "number",
  ]);
});

it("keeps values when a task leaves the project and shows them on return", async () => {
  await standardFields();
  const { num } = await task("Traveller", { Customer: "Pear Farm" });
  const other = `${project}-other`;
  await op("project.create", { slug: other, name: "Other", tier: "firma" });
  await op("field.add", { project: other, name: "Colour", kind: "text" });
  await op("task.update", {
    id: num,
    project: other,
    customFields: { Colour: "green" },
  });
  expect(await fields(num)).toEqual({ Colour: "green" });
  const [card] = await op("task.list", { project: other });
  expect(card.customFields).toEqual({ Colour: "green" });
  await op("task.update", { id: num, project });
  expect(await fields(num)).toMatchObject({ Customer: "Pear Farm" });
});

it("renames, moves and changes choices without losing values", async () => {
  await standardFields();
  const { num } = await task("Keep me", { Season: "Winter", Customer: "Ann" });
  await op("field.update", {
    project,
    field: "Season",
    newName: "Time of year",
    position: 1,
    renameChoices: { Winter: "Cold" },
  });
  expect(await fields(num)).toMatchObject({ "Time of year": "Cold" });
  expect((await op("field.list", { project })).map(({ name }) => name)).toEqual(
    ["Time of year", "Customer", "Estimate", "Review on", "Signed"],
  );
  const without = {
    project,
    field: "Time of year",
    choices: ["Summer", "Spring"],
  };
  await expect(op("field.update", without)).rejects.toThrow(
    `1 tasks use a choice this removes (Cold): Z-${num}.`,
  );
  await op("field.update", { ...without, clearRemoved: true });
  expect(await fields(num)).toMatchObject({ "Time of year": null });
  await expect(
    op("field.update", { project, field: "Customer", newName: "signed" }),
  ).rejects.toThrow('already has a field "Signed"');
  await expect(
    op("field.update", { project, field: "Customer", choices: ["A"] }),
  ).rejects.toThrow("text field without choices");
});

it("hides an archived field with its values and brings both back", async () => {
  await standardFields();
  const { num } = await task("Hidden", { Customer: "Ann" });
  await op("field.archive", { project, field: "Customer" });
  expect(await fields(num)).not.toHaveProperty("Customer");
  expect((await op("task.list", { project }))[0]).not.toHaveProperty(
    "customFields",
  );
  await expect(
    op("task.update", { id: num, customFields: { Customer: "Bob" } }),
  ).rejects.toThrow('"Customer" is archived');
  await expect(titles({ customFields: { Customer: "Ann" } })).rejects.toThrow(
    'No field "Customer"',
  );
  await expect(
    op("field.add", { project, name: "customer", kind: "text" }),
  ).rejects.toMatchObject({ hint: expect.stringContaining("field.restore") });
  expect(await op("field.list", { project, archived: true })).toHaveLength(5);
  await op("field.restore", { project, field: "Customer" });
  expect(await fields(num)).toMatchObject({ Customer: "Ann" });
});

it("limits the number of fields in a project", async () => {
  for (let i = 0; i < 30; i++)
    await op("field.add", { project, name: `Field ${i}`, kind: "text" });
  await expect(
    op("field.add", { project, name: "One more", kind: "text" }),
  ).rejects.toThrow("at most 30 fields");
  await expect(
    op("field.add", { project, name: "x", kind: "choice" }),
  ).rejects.toThrow("needs choices");
});

it("records changes in the task's history, tells live clients and undoes them", async () => {
  await standardFields();
  const { num, id } = await task("History", { Customer: "Ann" });
  const bus = new EventBus();
  const seen: LiveEvent[] = [];
  bus.subscribe((event) => seen.push(event));
  await callOp(ctx(owner, { bus }), "task.update", {
    id: num,
    customFields: { Customer: "Bob", Estimate: 3 },
  });
  expect(seen).toMatchObject([{ entity: "task", id, op: "task.update" }]);
  const [entry] = await op("history.list", { task: num, limit: 1 });
  expect(entry).toMatchObject({
    op: "task.update",
    before: { customFields: { Customer: "Ann", Estimate: null } },
    after: { customFields: { Customer: "Bob", Estimate: 3 } },
  });
  await op("history.revert", { id: entry.id });
  expect(await fields(num)).toMatchObject({ Customer: "Ann", Estimate: null });
});

it("files field changes under their project and undoes them", async () => {
  await standardFields();
  const { num } = await task("Undo", { Season: "Winter" });
  await op("field.update", {
    project,
    field: "Season",
    choices: ["Spring"],
    clearRemoved: true,
  });
  const [entry] = await op("history.list", { project, limit: 1 });
  expect(entry).toMatchObject({
    op: "field.update",
    entity: "project",
    before: { taskField: { name: "Season" } },
  });
  await op("history.revert", { id: entry.id });
  expect(await fields(num)).toMatchObject({ Season: "Winter" });
  // A field in use is archived, not undone away.
  const added = (await op("history.list", { project })).find(
    (event) =>
      event.op === "field.add" &&
      (event.after?.taskField as s.Snapshot | undefined)?.name === "Season",
  );
  await expect(
    op("history.revert", { id: added?.id ?? "" }),
  ).rejects.toMatchObject({ code: "conflict" });
});

it("cleans up with the task and the project, and undo restores both", async () => {
  await standardFields();
  const { num, id } = await task("Gone", { Customer: "Ann" });
  const stored = () =>
    database.db
      .select()
      .from(taskFieldValue)
      .where(eq(taskFieldValue.taskId, id));
  await op("task.status", { id: num, status: "trash" });
  const deleted = await op("task.delete", { id: num });
  expect(await stored()).toEqual([]);
  await op("history.revert", { id: deleted.eventId ?? "" });
  expect(await stored()).toHaveLength(1);

  const row = await op("project.get", { slug: project });
  const other = `${project}-target`;
  await op("project.create", { slug: other, name: "Target", tier: "firma" });
  const moved = await op("project.delete", {
    slug: project,
    content: "move",
    target: other,
  });
  const left = () =>
    database.db.select().from(taskField).where(eq(taskField.projectId, row.id));
  expect(await left()).toEqual([]);
  expect(await stored()).toEqual([]);
  await op("history.revert", { id: moved.eventId ?? "" });
  expect(await left()).toHaveLength(5);
  expect(await stored()).toHaveLength(1);
  await op("project.delete", { slug: project, content: "delete" });
  expect(await left()).toEqual([]);
  expect(await stored()).toEqual([]);
});

it("loads the values of a page with one query, however many tasks it has", async () => {
  await standardFields();
  await task("one", { Customer: "Ann", Estimate: 1 });
  const small = await database.statements(() => op("task.list", { project }));
  for (let i = 0; i < 12; i++)
    await task(`more ${i}`, { Customer: "Ann", Estimate: i });
  const large = await database.statements(() => op("task.list", { project }));
  expect(large).toHaveLength(small.length);
});

it("takes a field's id wherever it takes the name", async () => {
  await standardFields();
  await task("small", { Estimate: 1 });
  await task("large", { Estimate: 7 });
  const id = (await op("field.list", { project }))[1].id;
  expect(
    await titles({ customFields: { [id]: 7 }, sortField: "Estimate" }),
  ).toEqual(["large"]);
  expect(await titles({ sortField: id, descending: true })).toEqual([
    "large",
    "small",
  ]);
});

it("refuses numbers it cannot keep and text the database cannot store", async () => {
  await standardFields();
  const { num } = await task("Exact");
  const set = (customFields: Record<string, string | number>) =>
    op("task.update", { id: num, customFields });
  for (const text of ["0x10", "0b1", "Infinity", "1,5", "1e400"])
    await expect(set({ Estimate: text })).rejects.toThrow("takes a number");
  for (const large of ["12345678901234567890", -1e20])
    await expect(set({ Estimate: large })).rejects.toThrow("is too large");
  await set({ Estimate: "-.5e1" });
  expect(await fields(num)).toMatchObject({ Estimate: -5 });
  for (const text of ["a\0b", "a\ud800b"]) {
    await expect(set({ Customer: text })).rejects.toMatchObject({
      code: "validation",
    });
    for (const input of [
      { name: text, kind: "text" as const },
      { name: "Colour", kind: "choice" as const, choices: [text] },
    ])
      await expect(op("field.add", { project, ...input })).rejects.toThrow(
        "characters that cannot be stored",
      );
  }
  await set({ Customer: "Pear \u{1f350}" });
});

it("refuses a field name that every object already has", async () => {
  for (const name of ["__proto__", "constructor"])
    await expect(
      op("field.add", { project, name, kind: "text" }),
    ).rejects.toThrow("Choose another name");
});

it("gives a removed choice's name to a renamed one in one change", async () => {
  await standardFields();
  const { num: summer } = await task("Summer", { Season: "Summer" });
  const { num: winter } = await task("Winter", { Season: "Winter" });
  const swap = {
    project,
    field: "Season",
    renameChoices: { Winter: "Summer" },
  };
  await expect(op("field.update", swap)).rejects.toThrow("the same name");
  const change = { ...swap, choices: ["Spring", "Summer"] };
  await expect(op("field.update", change)).rejects.toThrow(
    `1 tasks use a choice this removes (Summer): Z-${summer}.`,
  );
  await op("field.update", { ...change, clearRemoved: true });
  expect(await fields(summer)).toMatchObject({ Season: null });
  expect(await fields(winter)).toMatchObject({ Season: "Summer" });
});
