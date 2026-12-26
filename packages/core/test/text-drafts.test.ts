import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { readAs } from "../src/acl/identity.ts";
import { textDraft } from "../src/db/schema-ours.ts";
import { createTestDb, hideProjects } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  schema as s,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let person: Actor;
let agent: Actor;
let now = Date.parse("2026-11-12T10:00:00Z");
const as = (actor: Actor, more: Partial<OpContext> = {}): OpContext => ({
  db: database.db,
  actor,
  now: new Date(now++),
  via: actor.kind === "agent" ? "mcp" : "ui",
  ...more,
});
const access = (level: "edit" | "view" | "none") =>
  callOp(as(owner), "group.project", { group: "Team", project: "open", level });

beforeAll(async () => {
  database = await createTestDb();
  const { db } = database;
  await hideProjects(db);
  [owner, person] = await db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "Lee", handle: "lee" },
      { kind: "human", name: "Pia", handle: "pia" },
    ])
    .returning();
  [agent] = await db
    .insert(s.actor)
    .values({ kind: "agent", name: "Bee", handle: "bee", ownerId: owner.id })
    .returning();
  for (const slug of ["open", "closed"])
    await callOp(as(owner), "project.create", { slug, name: slug });
  await callOp(as(owner), "group.create", { name: "Team" });
  await callOp(as(owner), "group.member", {
    group: "Team",
    person: "pia",
    member: true,
  });
});
afterAll(() => database.close());

it("guards the row itself on a downgrade, move and deletion", async () => {
  const doc = await callOp(as(owner), "doc.create", {
    slug: "moving",
    title: "Moving",
    project: "open",
  });
  const { db } = database;
  await db
    .insert(textDraft)
    .values({
      kind: "page",
      docId: doc.id,
      text: "unreleased",
      base: "",
      since: new Date(now).toISOString(),
      changedAt: new Date(now).toISOString(),
      contributors: [owner.id],
    });
  const read = (actor: Actor) =>
    readAs(as(actor), (tx) => tx.select().from(textDraft));
  await access("edit");
  expect(await read(person)).toHaveLength(1);
  await callOp(as(owner), "access.limit", { agent: agent.handle, projects: [] });
  expect(await read(agent)).toEqual([]);
  await callOp(as(owner), "access.limit", { agent: agent.handle, projects: null });
  for (const level of ["view", "none"] as const) {
    await access(level);
    expect(await read(person)).toEqual([]);
  }
  await access("edit");
  const project = await db.query.project.findFirst({
    where: eq(s.project.slug, "closed"),
  });
  await db
    .update(s.doc)
    .set({ projectId: project?.id })
    .where(eq(s.doc.id, doc.id));
  expect(await read(person)).toEqual([]);
  expect(await read(owner)).toHaveLength(1);
  await db.delete(s.docVersion).where(eq(s.docVersion.docId, doc.id));
  await db.delete(s.doc).where(eq(s.doc.id, doc.id));
  expect(await read(owner)).toEqual([]);
});
