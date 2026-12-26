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
  type OpContext,
  schema as s,
} from "../src/index.ts";
import { resolveRelayTarget } from "../src/relay.ts";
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
  expect(await resolveRelayTarget(c, { to: "ST1-1" })).toMatchObject({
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
