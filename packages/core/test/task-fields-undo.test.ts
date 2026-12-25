import { eq } from "drizzle-orm";
import { afterAll, beforeAll, beforeEach, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpInput,
  type OpName,
  schema as s,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let number = 0;
let project: string;
const op = <N extends OpName>(name: N, input: OpInput<N>) =>
  callOp(
    {
      db: database.db,
      actor: owner,
      now: new Date("2026-12-25T09:00:00Z"),
      via: "api",
      background: database.background,
    },
    name,
    input,
  );
const task = (title: string, Season?: string) =>
  op("task.create", {
    title,
    project,
    ...(Season && { customFields: { Season } }),
  });
const season = async (num: number) =>
  (await op("task.get", { id: num })).customFields?.Season;
const choices = async () => (await op("field.list", { project }))[0].choices;
const change = (input: Partial<OpInput<"field.update">>) =>
  op("field.update", { project, field: "Season", ...input });
/** The newest history entry of the project or of one task. */
const latest = async (of: { project: string } | { task: number }) =>
  (await op("history.list", { ...of, limit: 1 }))[0].id;
const undo = (id: string) => op("history.revert", { id });

beforeAll(async () => {
  database = await createTestDb();
  [owner] = await database.db
    .insert(s.actor)
    .values({ kind: "human", role: "owner", name: "Mara", handle: "mara" })
    .returning();
}, 30_000);
afterAll(async () => database.close());
beforeEach(async () => {
  project = `meadow-${++number}`;
  await op("project.create", { slug: project, name: project, tier: "firma" });
  await op("field.add", {
    project,
    name: "Season",
    kind: "choice",
    choices: ["Summer", "Winter"],
  });
});

it("refuses to bring back a value whose choice was renamed or removed", async () => {
  const { num } = await task("Mow", "Winter");
  await op("task.update", { id: num, customFields: { Season: "Summer" } });
  const edit = await latest({ task: num });
  await change({ renameChoices: { Winter: "Cold" } });
  await expect(undo(edit)).rejects.toMatchObject({
    code: "conflict",
    message: `After this undo, tasks would hold a value that is not a choice of Season (Winter): Z-${num}.`,
  });
  expect(await season(num)).toBe("Summer");
  // The way out the refusal names: bring the choice back, then undo.
  await change({ choices: ["Summer", "Cold", "Winter"] });
  await undo(edit);
  expect(await season(num)).toBe("Winter");
});

it("refuses to undo a rename while another task took the new name", async () => {
  const { num: before } = await task("Before", "Winter");
  await change({ renameChoices: { Winter: "Cold" } });
  const rename = await latest({ project });
  const { num: later } = await task("Later", "Cold");
  await expect(undo(rename)).rejects.toThrow(`Season (Cold): Z-${later}.`);
  expect(await choices()).toEqual(["Summer", "Cold"]);
  expect(await season(before)).toBe("Cold");
  await op("task.update", { id: later, customFields: { Season: null } });
  await undo(rename);
  expect(await choices()).toEqual(["Summer", "Winter"]);
  expect(await season(before)).toBe("Winter");
});

it("refuses to undo a new choice that tasks use, and names five of them", async () => {
  await change({ choices: ["Summer", "Winter", "New"] });
  const added = await latest({ project });
  const nums: number[] = [];
  for (let i = 0; i < 6; i++) nums.push((await task(`Use ${i}`, "New")).num);
  const named = nums.slice(0, 5).map((num) => `Z-${num}`);
  await expect(undo(added)).rejects.toThrow(
    `Season (New): ${named.join(", ")} and more.`,
  );
  expect(await choices()).toEqual(["Summer", "Winter", "New"]);
});

it("refuses to undo a project's creation while it has fields", async () => {
  const [created] = (await op("history.list", { project })).filter(
    (event) => event.op === "project.create",
  );
  const { num } = await task("Leaves", "Winter");
  const other = `${project}-other`;
  await op("project.create", { slug: other, name: "Other", tier: "firma" });
  await op("task.update", { id: num, project: other });
  await expect(undo(created.id)).rejects.toThrow(
    "Cannot undo project creation while dependent fields exist.",
  );
  await op("task.update", { id: num, project });
  expect(await season(num)).toBe("Winter");
});

it("still undoes the creation of a project without fields", async () => {
  const slug = `${project}-bare`;
  await op("project.create", { slug, name: "Bare", tier: "firma" });
  await undo(await latest({ project: slug }));
  expect(
    await database.db.select().from(s.project).where(eq(s.project.slug, slug)),
  ).toEqual([]);
});

it("restores a deleted task's value once its field is back", async () => {
  const [added] = (await op("history.list", { project })).filter(
    (event) => event.op === "field.add",
  );
  const { num } = await task("Gone", "Winter");
  await op("task.status", { id: num, status: "trash" });
  const deleted = await op("task.delete", { id: num });
  const without = await undo(added.id);
  expect(await op("field.list", { project })).toEqual([]);
  await expect(undo(deleted.eventId ?? "")).rejects.toMatchObject({
    code: "conflict",
  });
  await undo(without.id);
  await undo(deleted.eventId ?? "");
  expect(await season(num)).toBe("Winter");
});
