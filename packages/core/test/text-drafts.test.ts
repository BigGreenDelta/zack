import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { readAs } from "../src/acl/identity.ts";
import { textDraft } from "../src/db/schema-ours.ts";
import { createTestDb, hideProjects } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  EventBus,
  invokeOpWithEvents,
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
  await db.insert(textDraft).values({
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
  await callOp(as(owner), "access.limit", {
    agent: agent.handle,
    projects: [],
  });
  expect(await read(agent)).toEqual([]);
  await callOp(as(owner), "access.limit", {
    agent: agent.handle,
    projects: null,
  });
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

const page = async (slug: string, bodyMd = "First\n\nLast") => {
  const { id } = await callOp(as(owner), "doc.create", {
    slug,
    title: slug,
    bodyMd,
    project: "open",
  });
  return { kind: "page" as const, id };
};
type Target = { kind: "page" | "rules" | "task"; id?: string };
const start = async (
  target: Target,
  text: string,
  replaces = "First\n\nLast",
  actor = owner,
) => {
  const result = await callOp(as(actor), "draft.save", {
    ...target,
    text,
    replaces,
    revision: null,
  });
  if (result.status !== "saved") throw new Error("Expected a save.");
  return result.draft;
};

it("never sends a draft to viewers, ordinary agent reads, history, links or search", async () => {
  const slug = "private-edit";
  const target = await page(slug);
  const link = await page("reference");
  const secret = "copperfalcon";
  const bus = new EventBus();
  const live: unknown[] = [];
  bus.subscribe((event) => live.push(event));
  const save = await invokeOpWithEvents(as(owner, { bus }), "draft.save", {
    ...target,
    text: `${secret} [link](/wiki/reference)`,
    replaces: "First\n\nLast",
    revision: null,
  });
  expect(save.events).toEqual([]);
  expect(live).toEqual([]);
  const draft = (await callOp(as(owner), "draft.get", target)).draft;
  expect(draft?.text).toContain(secret);
  await access("view");
  for (const caller of [
    as(person),
    as(agent),
    as(owner, { via: "api" }),
    as(owner, { proposed: true }),
  ]) {
    for (const name of [
      "draft.get",
      "draft.changes",
      "draft.save",
      "draft.publish",
      "draft.discard",
    ]) {
      const error = await invokeOpWithEvents(caller, name, {
        ...target,
        ...(name === "draft.save" ? { text: "other", replaces: "other" } : {}),
        ...(name === "draft.get" || name === "draft.changes"
          ? {}
          : { revision: draft?.revision }),
      }).then(
        () => null,
        (e) => e,
      );
      expect(error).toMatchObject({ code: "forbidden" });
      expect(JSON.stringify(error) + String(error)).not.toContain(secret);
    }
    const answers = await Promise.all([
      callOp(caller, "doc.get", { slug }),
      callOp(caller, "doc.history", { slug }),
      callOp(caller, "history.list", { entityId: target.id }),
      callOp(caller, "search", { query: secret }),
      callOp(caller, "prime", { topic: slug }),
    ]);
    expect(answers[0]).toMatchObject({ bodyMd: "First\n\nLast" });
    expect(answers[1]).toHaveLength(1);
    expect(answers[2]).toHaveLength(1);
    expect(JSON.stringify(answers)).not.toContain(secret);
  }
  expect(
    await database.db.query.docLink.findMany({
      where: eq(s.docLink.targetDocId, link.id),
    }),
  ).toEqual([]);
  await access("none");
  await expect(callOp(as(person), "draft.get", target)).rejects.toMatchObject({
    code: "not_found",
  });
});

it("merges concurrent edits, publishes once, and keeps a later draft on undo", async () => {
  await access("edit");
  const target = await page("shared");
  const first = await start(target, "Mine\n\nLast");
  const second = await start(target, "First\n\nYours", undefined, person);
  expect(second).toMatchObject({
    text: "Mine\n\nYours",
    since: first.since,
    contributors: [owner.id, person.id],
    changedBy: person.id,
  });
  const diff = await callOp(as(person), "draft.changes", target);
  expect(diff.changes[0].added).toContain("Mine");
  await expect(
    callOp(as(owner), "draft.discard", { ...target, revision: first.revision }),
  ).rejects.toMatchObject({ code: "conflict" });
  const bus = new EventBus(),
    live: unknown[] = [];
  bus.subscribe((e) => live.push(e));
  const publish = () =>
    callOp(as(person, { bus }), "draft.publish", {
      ...target,
      revision: second.revision,
    });
  const results = await Promise.allSettled([publish(), publish()]);
  expect(results.filter((r) => r.status === "fulfilled")).toHaveLength(1);
  expect(live).toHaveLength(1);
  expect(
    await callOp(as(owner), "doc.history", { slug: "shared" }),
  ).toHaveLength(2);
  const history = await callOp(as(owner), "history.list", {
    entityId: target.id,
  });
  expect(history).toHaveLength(2);
  const later = await start(target, "Later", "Mine\n\nYours");
  await callOp(as(owner), "history.revert", { id: history[0].id });
  expect(await callOp(as(owner), "draft.get", target)).toMatchObject({
    published: "First\n\nLast",
    draft: { text: "Later", clash: true },
  });
  await callOp(as(owner), "draft.discard", {
    ...target,
    revision: later.revision,
  });
  expect((await callOp(as(owner), "draft.get", target)).draft).toBeNull();
});

it("merges incoming changes and requires a current resolution on overlapping text", async () => {
  const slug = "overlap";
  const target = await page(slug);
  const first = await start(target, "Mine\n\nLast");
  await callOp(as(owner), "doc.update", {
    slug,
    title: "New",
    bodyMd: "First\n\nEdited",
  });
  expect((await callOp(as(owner), "draft.get", target)).draft?.text).toBe(
    "Mine\n\nEdited",
  );
  await callOp(as(owner), "doc.update", { slug, bodyMd: "Other\n\nEdited" });
  const clash = await callOp(as(owner), "draft.publish", {
    ...target,
    revision: first.revision,
  });
  expect(clash).toMatchObject({
    status: "clash",
    published: "Other\n\nEdited",
    draft: { text: "Mine\n\nEdited", clash: true },
  });
  const resolve = {
    ...target,
    text: "Both",
    draftId: first.id,
    replaces: "Mine\n\nEdited",
    revision: first.revision,
  };
  await expect(
    callOp(as(owner), "draft.save", { ...resolve, resolveAgainst: "old" }),
  ).rejects.toMatchObject({ code: "conflict" });
  const saved = await callOp(as(owner), "draft.save", {
    ...resolve,
    resolveAgainst: clash.published,
  });
  expect(saved).toMatchObject({
    status: "saved",
    draft: { text: "Both", clash: false },
  });
});

it("keeps agent rules owner-only and out of the manual until publication", async () => {
  const target = { kind: "rules" as const };
  await callOp(as(owner), "agent.rules", { text: "Existing" });
  const draft = await start(target, "Unseen", "Existing");
  for (const caller of [
    as(person),
    as(agent),
    as(owner, { via: "cli" }),
    as(agent, { via: "ui" }),
  ])
    await expect(callOp(caller, "draft.get", target)).rejects.toMatchObject({
      code: "forbidden",
    });
  expect((await callOp(as(agent), "prime", {})).workspaceRules).toContain(
    "Existing",
  );
  await callOp(as(owner), "draft.publish", {
    ...target,
    revision: draft.revision,
  });
  expect((await callOp(as(agent), "prime", {})).workspaceRules).toContain(
    "Unseen",
  );
  const [entry] = await callOp(as(owner), "history.list", {
    entity: "workspace_settings",
  });
  await callOp(as(owner), "history.revert", { id: entry.id });
  expect((await callOp(as(owner), "agent.rules", {})).text).toBe("Existing");
});

it("publishes a task description on the panel's publish call, with the same clash rule", async () => {
  await access("edit");
  const task = await callOp(as(owner), "task.create", {
    title: "Plan",
    body: "First\n\nLast",
    project: "open",
  });
  const target = { kind: "task" as const, id: task.id };
  const draft = await start(target, "First\n\nSecret");
  const get = () => callOp(as(agent), "task.get", { id: task.num });
  expect((await get()).body).toBe("First\n\nLast");
  await access("view");
  await expect(callOp(as(person), "draft.get", target)).rejects.toMatchObject({
    code: "forbidden",
  });
  await callOp(as(owner), "task.update", {
    id: task.num,
    title: "New name",
    body: "Changed\n\nLast",
  });
  const publish = () =>
    callOp(as(owner), "draft.publish", { ...target, revision: draft.revision });
  expect(await publish()).toMatchObject({
    status: "published",
    published: "Changed\n\nSecret",
  });
  expect(await get()).toMatchObject({
    title: "New name",
    body: "Changed\n\nSecret",
  });
  const later = await start(target, "Later", "Changed\n\nSecret");
  await callOp(as(owner), "task.update", { id: task.num, body: "Outgoing" });
  expect(
    await callOp(as(owner), "draft.publish", {
      ...target,
      revision: later.revision,
    }),
  ).toMatchObject({
    status: "clash",
    published: "Outgoing",
    draft: { text: "Later" },
  });
});
