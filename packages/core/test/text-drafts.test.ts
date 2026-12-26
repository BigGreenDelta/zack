import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { readAs } from "../src/acl/identity.ts";
import { textDraft } from "../src/db/schema-ours.ts";
import {
  type Actor,
  callOp,
  EventBus,
  invokeOpWithEvents,
  type OpContext,
  type OpInput,
  schema as s,
} from "../src/index.ts";
import { manifest } from "../src/ops/index.ts";
import { formatResult } from "../src/output.ts";
import { groupedTools } from "../src/tools.ts";
import { realRules } from "./any-db.ts";

let database: Awaited<ReturnType<typeof realRules>>;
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
// Only the full role can set group rights, even in ZACK_ACL=always tests.
async function grant<
  N extends "group.create" | "group.member" | "group.project" | "access.limit",
>(name: N, input: OpInput<N>) {
  vi.stubEnv("ZACK_ACL", undefined);
  try {
    await callOp(as(owner), name, input);
  } finally {
    vi.unstubAllEnvs();
  }
}
const access = (level: "edit" | "view" | "none") =>
  grant("group.project", { group: "Team", project: "open", level });

beforeAll(async () => {
  database = await realRules();
  const { db } = database;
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
  await grant("group.create", { name: "Team" });
  await grant("group.member", {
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
  await grant("access.limit", {
    agent: agent.handle,
    projects: [],
  });
  expect(await read(agent)).toEqual([]);
  await grant("access.limit", {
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

it("marks drafts only in editors' trees and sends marker changes in deltas", async () => {
  const target = await page("tree-marker", "");
  await access("edit");
  const tree = (actor: Actor, known?: string) =>
    callOp(as(actor), "doc.tree", { known });
  const initial = await tree(person);
  const saved = await callOp(as(owner), "draft.save", {
    ...target,
    firstPublication: true,
    text: "Hidden",
    replaces: "",
    revision: null,
  });
  const marker = await tree(person, initial.stamp);
  expect(
    (marker.changed ?? marker.pages)?.find((row) => row.id === target.id)
      ?.sharedDraft,
  ).toBe("first");
  expect(JSON.stringify(marker)).not.toContain("Hidden");
  await access("view");
  const lost = await tree(person, marker.stamp);
  expect(
    (lost.changed ?? lost.pages)?.find((row) => row.id === target.id),
  ).not.toHaveProperty("sharedDraft");
  expect(
    (await tree(agent)).pages?.find((row) => row.id === target.id),
  ).not.toHaveProperty("sharedDraft");
  if (!saved.draft) throw new Error("Expected draft");
  await callOp(as(owner), "draft.publish", {
    ...target,
    revision: saved.draft.revision,
  });
  expect(
    (await tree(owner)).pages?.find((row) => row.id === target.id),
  ).not.toHaveProperty("sharedDraft");
});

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
  const date = async () =>
    (await callOp(as(owner), "agent.rules", {})).publishedAt;
  const before = await date();
  expect(before).toBeTruthy();
  const draft = await start(target, "Unseen", "Existing");
  expect(await date()).toBe(before);
  expect(
    await readAs(as(person), (db) =>
      db.select().from(textDraft).where(eq(textDraft.id, draft.id)),
    ),
  ).toEqual([]);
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
  expect(await date()).not.toBe(before);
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
  const list = await callOp(as(agent), "task.list", {});
  const brief = formatResult("task.list", list, { compact: true });
  expect(brief).toContain("Newer draft");
  expect(brief).not.toContain("Secret");
  await callOp(as(owner), "draft.ask", {
    ...target,
    revision: draft.revision,
    agent: agent.handle,
  });
  const helped = await callOp(as(agent), "task.get", {
    id: task.num,
    draftHelp: true,
  });
  expect(helped.draftText).toBe(draft.text);
  expect(formatResult("task.get", helped)).toContain(draft.text);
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

it("gives an agent the line, and the text only on both a personal request and Edit", async () => {
  const slug = "ask-here";
  const target = await page(slug, "");
  const secret = "meadowlark";
  const saved = await callOp(as(owner), "draft.save", {
    ...target,
    firstPublication: true,
    text: secret,
    replaces: "",
    revision: null,
  });
  if (saved.status !== "saved") throw new Error("Missing first draft");
  const read = (draftHelp?: boolean) =>
    callOp(as(agent), "doc.get", { slug, draftHelp });
  const invite = () =>
    callOp(as(owner), "draft.ask", {
      ...target,
      revision: saved.draft.revision,
      agent: agent.handle,
    });
  const limit = (level: "view" | "edit") =>
    grant("access.limit", {
      agent: agent.handle,
      projects: [{ project: "open", level }],
    });
  await limit("view");
  const ordinary = await read();
  expect(
    (await callOp(as(owner), "draft.get", { ...target, helpers: true }))
      .helpers,
  ).toEqual([]);
  expect(ordinary.draftNotice).toMatch(/Draft only by @lee since .*draftHelp/);
  expect(ordinary.bodyMd).toBe("");
  expect(
    formatResult("doc.list", await callOp(as(agent), "doc.list", {}), {
      compact: true,
    }),
  ).toContain("Draft only");
  expect(JSON.stringify(ordinary)).not.toContain(secret);
  expect(formatResult("doc.get", ordinary, { compact: true })).toContain(
    ordinary.draftNotice,
  );
  expect(
    (await callOp(as(agent), "doc.list", {})).find((p) => p.id === target.id)
      ?.draftNotice,
  ).toBe(ordinary.draftNotice);
  expect(
    (await callOp(as(agent), "doc.tree", {})).pages?.find(
      (p) => p.id === target.id,
    )?.draftNotice,
  ).toBe(ordinary.draftNotice);
  await expect(invite()).rejects.toMatchObject({ code: "forbidden" });
  await limit("edit");
  const asAgent = () =>
    readAs(as(agent), (db) =>
      db.select().from(textDraft).where(eq(textDraft.id, saved.draft.id)),
    );
  expect(await asAgent()).toEqual([]);
  await expect(read(true)).rejects.toMatchObject({ code: "forbidden" });
  await invite();
  expect(await asAgent()).toHaveLength(1);
  expect(await read()).not.toHaveProperty("draftText");
  const helped = await read(true);
  expect(helped.draftText).toBe(secret);
  expect(formatResult("doc.get", helped)).toContain(secret);
  await expect(
    callOp(as(agent, { scopes: ["zack:read"] }), "doc.get", {
      slug,
      draftHelp: true,
    }),
  ).rejects.toMatchObject({ code: "forbidden" });
  const tool = groupedTools(manifest).find((t) => t.name === "zack_doc");
  expect(JSON.stringify(tool?.inputSchema)).not.toContain("draftHelp");
  expect(
    (await tool?.resolve({ action: "get", slug, draftHelp: true }))?.input,
  ).toMatchObject({ draftHelp: true });
  await limit("view");
  expect(await asAgent()).toEqual([]);
  await expect(read(true)).rejects.toMatchObject({ code: "forbidden" });
  await grant("access.limit", {
    agent: agent.handle,
    projects: [],
  });
  await expect(read()).rejects.toMatchObject({ code: "not_found" });
  await grant("access.limit", {
    agent: agent.handle,
    projects: null,
  });
  await callOp(as(owner), "draft.save", {
    ...target,
    draftId: saved.draft.id,
    revision: saved.draft.revision,
    replaces: secret,
    text: "Next",
  });
  await expect(read(true)).rejects.toMatchObject({ code: "forbidden" });
});

it("rebases applied agent edits and leaves the draft intact on a clash", async () => {
  const slug = "apply-agent";
  const target = await page(slug);
  const draft = await start(target, "Unpublished\n\nLast");
  const edit = async (bodyMd: string) => {
    const { updatedAt } = await callOp(as(agent), "doc.get", { slug });
    const result = await callOp(as(agent), "doc.update", {
      slug,
      bodyMd,
      expectedUpdatedAt: updatedAt,
    });
    expect(JSON.stringify(result)).not.toContain("Unpublished");
    expect(result).toMatchObject({
      bodyMd,
      draftNotice: expect.stringMatching(/Newer draft/),
    });
  };
  await edit("First\n\nAgent");
  await edit("Conflict\n\nAgent");
  const [stored] = await database.db
    .select()
    .from(textDraft)
    .where(eq(textDraft.id, draft.id));
  expect(stored).toMatchObject({ text: "Unpublished\n\nAgent", clash: true });
});

it("reminds only the last editor once after a day and removes the card when the draft ends", async () => {
  await access("edit");
  const target = await page("forgotten");
  const first = await start(target, "Working");
  const last = await callOp(as(person), "draft.save", {
    ...target,
    draftId: first.id,
    revision: first.revision,
    replaces: first.text,
    text: "Not ready",
  });
  if (last.status !== "saved") throw new Error("Expected a save.");
  const due = Date.parse(last.draft.changedAt) + 86400000;
  const sweep = (at: number) =>
    callOp(
      as(owner, { via: "system", now: new Date(at), memoryModel: null }),
      "sweep",
      {},
    );
  const cards = async (actor: Actor) =>
    (await callOp(as(actor), "inbox.list", {})).filter(
      (c) => c.id === first.id,
    );
  await sweep(due - 1);
  expect(await cards(person)).toHaveLength(0);
  await sweep(due);
  await sweep(due + 1);
  expect(await cards(owner)).toHaveLength(0);
  const mine = await cards(person);
  expect(mine).toHaveLength(1);
  expect(JSON.stringify(mine)).not.toContain("Not ready");
  await access("view");
  expect(await cards(person)).toHaveLength(0);
  await access("edit");
  await callOp(as(owner), "draft.publish", {
    ...target,
    revision: last.draft.revision,
  });
  expect(await cards(person)).toHaveLength(0);
  const rules = { kind: "rules" as const };
  const reminder = await start(
    rules,
    "Future",
    (await callOp(as(owner), "agent.rules", {})).text,
  );
  await sweep(due + 86400000);
  const card = () =>
    database.db.query.inboxItem.findFirst({
      where: eq(s.inboxItem.id, reminder.id),
    });
  expect(await card()).toMatchObject({ actorId: owner.id, kind: "notice" });
  await callOp(as(owner), "draft.discard", {
    ...rules,
    revision: reminder.revision,
  });
  expect(await card()).toBeUndefined();
});

it("keeps a suggestion separate until acceptance and never groups publications", async () => {
  const slug = "suggestions";
  const target = await page(slug);
  await callOp(as(owner), "doc.update", { slug, fixed: true });
  const draft = await start(target, "Private\n\nLast");
  const proposed = await callOp(as(agent), "doc.update", {
    slug,
    bodyMd: "First\n\nOffered",
  });
  if (!("suggestionId" in proposed)) throw new Error("Missing suggestion");
  expect(proposed.draftNotice).toContain("Newer draft");
  expect(JSON.stringify(proposed)).not.toContain("Private");
  const before = await callOp(as(owner), "draft.get", target);
  expect(before.draft).toMatchObject({ text: draft.text });
  await callOp(as(owner), "suggestion.apply", { id: proposed.suggestionId });
  const publish = (revision: string) =>
    callOp(as(owner), "draft.publish", { ...target, revision });
  const first = await publish(draft.revision);
  expect(first.published).toBe("Private\n\nOffered");
  const another = await start(target, "Again", first.published);
  await publish(another.revision);
  const history = await callOp(as(owner), "history.list", {
    entityId: target.id,
  });
  expect(history.filter((e) => e.op === "draft.publish")).toHaveLength(2);
});

it("refuses an overlapping save and late writes from an ended draft", async () => {
  const target = await page("late");
  const original = await start(target, "Local");
  const input = {
    ...target,
    draftId: original.id,
    revision: original.revision,
    replaces: "Local",
  };
  const saved = await callOp(as(owner), "draft.save", {
    ...input,
    text: "Newer",
  });
  if (saved.status !== "saved") throw new Error("Missing save");
  expect(
    await callOp(as(owner), "draft.save", { ...input, text: "Other" }),
  ).toMatchObject({ status: "clash", draft: { text: "Newer" } });
  await callOp(as(owner), "draft.discard", {
    ...target,
    revision: saved.draft.revision,
  });
  const next = await start(target, "Fresh");
  await expect(
    callOp(as(owner), "draft.save", { ...input, text: "Late" }),
  ).rejects.toMatchObject({ code: "conflict" });
  expect((await callOp(as(owner), "draft.get", target)).draft?.id).toBe(
    next.id,
  );
});

it("clears a draft on typing back or when publication catches up", async () => {
  const target = await page("back-to-original");
  const first = await start(target, "Draft");
  expect(
    await callOp(as(owner), "draft.save", {
      ...target,
      revision: first.revision,
      draftId: first.id,
      replaces: first.text,
      text: "First\n\nLast",
    }),
  ).toMatchObject({ status: "cleared", draft: null });
  await start(target, "New");
  await callOp(as(owner), "doc.update", {
    slug: "back-to-original",
    bodyMd: "New",
  });
  expect((await callOp(as(owner), "draft.get", target)).draft).toBeNull();
});

it.each(["done", "approve"] as const)(
  "publishes the description in one task event on %s",
  async (action) => {
    await access("edit");
    const task = await callOp(as(owner), "task.create", {
      title: action,
      project: "open",
      body: "First\n\nLast",
      status: action === "approve" ? "draft" : "todo",
    });
    const target = { kind: "task" as const, id: task.id };
    const draft = await start(target, "Edited\n\nLast", undefined, person);
    const bus = new EventBus();
    const liveEvents: { entity: string; id: string }[] = [];
    bus.subscribe((e) => liveEvents.push(e));
    action === "done"
      ? await invokeOpWithEvents(as(owner, { bus }), "task.status", {
          id: task.num,
          status: "done",
        })
      : await invokeOpWithEvents(as(owner, { bus }), "task.approve", {
          id: task.num,
        });
    expect(
      liveEvents.filter((e) => e.entity === "task" && e.id === task.id),
    ).toHaveLength(1);
    const history = await callOp(as(owner), "history.list", {
      entityId: task.id,
    });
    expect(history).toHaveLength(2);
    expect(await callOp(as(owner), "draft.get", target)).toEqual({
      published: draft.text,
      draft: null,
    });
    expect(
      await callOp(as(agent), "task.get", { id: task.num }),
    ).not.toHaveProperty("draftNotice");
    const id = history[0].id;
    await start(target, "Next edit", draft.text, person);
    await access("view");
    await expect(
      callOp(as(person), "history.revert", { id }),
    ).rejects.toThrow();
    const undo = await callOp(as(owner), "history.revert", { id });
    expect(await callOp(as(owner), "task.get", { id: task.num })).toMatchObject(
      {
        status: task.status,
        body: draft.text,
      },
    );
    const kept = {
      published: draft.text,
      draft: { text: "Next edit", clash: false },
    };
    expect(await callOp(as(owner), "draft.get", target)).toMatchObject(kept);
    await callOp(as(owner), "history.revert", { id: undo.id });
    expect(await callOp(as(owner), "draft.get", target)).toMatchObject(kept);
  },
);

it("keeps an agent-closed description private and immediately reminds its editor", async () => {
  await access("edit");
  const task = await callOp(as(owner), "task.create", {
    title: "Verify",
    project: "open",
    assignee: agent.handle,
    body: "First\n\nLast",
  });
  const target = { kind: "task" as const, id: task.id };
  const draft = await start(target, "Pending", undefined, person);
  const bus = new EventBus();
  const live: unknown[] = [];
  bus.subscribe((e) => live.push(e));
  const result = await invokeOpWithEvents(as(agent, { bus }), "task.status", {
    id: task.num,
    status: "done",
    note: "All tests passed.",
  });
  expect(result.data).toMatchObject({ status: "done", body: "First\n\nLast" });
  expect(JSON.stringify(result)).not.toContain("Pending");
  expect(live).toContainEqual(
    expect.objectContaining({ op: "inbox.changed", audience: [person.id] }),
  );
  expect(
    (await callOp(as(person), "inbox.list", {})).filter(
      (c) => c.id === draft.id,
    ),
  ).toHaveLength(1);
  expect(await callOp(as(owner), "draft.get", target)).toMatchObject({
    draft: { text: "Pending" },
  });
  expect(await callOp(as(agent), "task.get", { id: task.num })).toMatchObject({
    draftNotice: expect.stringContaining("@pia"),
  });
});

it("does not overwrite a clash on close or publish when trashing or rejecting", async () => {
  for (const proposed of [false, true]) {
    const task = await callOp(as(owner), "task.create", {
      title: "Park",
      project: "open",
      status: proposed ? "draft" : "todo",
      body: "First\n\nLast",
    });
    const target = { kind: "task" as const, id: task.id };
    await start(target, "Pending");
    const id = task.num;
    await callOp(as(owner), "task.update", { id, body: "Published" });
    await expect(
      proposed
        ? callOp(as(owner), "task.approve", { id })
        : callOp(as(owner), "task.status", { id, status: "done" }),
    ).rejects.toMatchObject({
      code: "conflict",
      message: `Unpublished text conflicts with the published description of Z-${id}. Resolve the conflict in the task first.`,
    });
    if (proposed) await callOp(as(owner), "task.reject", { id });
    else await callOp(as(owner), "task.status", { id, status: "trash" });
    expect(await callOp(as(owner), "draft.get", target)).toMatchObject({
      published: "Published",
      draft: { text: "Pending", clash: true },
    });
  }
});

it("undo retains a discarded clash and cannot overwrite a newer edit", async () => {
  const target = await page("undo-clash", "Published");
  const undo = () =>
    callOp(as(owner), "draft.save", {
      ...target,
      text: "Discarded",
      replaces: "Previous",
      revision: null,
      restoreClash: true,
    });
  const first = await undo();
  expect(first).toMatchObject({
    status: "saved",
    draft: { clash: true, text: "Discarded" },
  });
  if (!first.draft) throw new Error("Missing draft");
  const input = { ...target, revision: first.draft.revision };
  expect(await callOp(as(owner), "draft.publish", input)).toMatchObject({
    status: "clash",
  });
  await callOp(as(owner), "draft.discard", input);
  await start(target, "Replacement", "Published");
  expect(await undo()).toMatchObject({
    status: "clash",
    draft: { text: "Replacement" },
  });
});

it.each(["publish", "discard"])(
  "shares the newest text until revocation, expiry or %s, never the next draft",
  async (end) => {
    const slug = `help-${end}`;
    const target = await page(slug, "First\n\nLast");
    const draft = await start(target, "Mine\n\nLast");
    const ask = (revoke = false) =>
      callOp(as(owner), "draft.ask", {
        ...target,
        agent: agent.handle,
        draftId: draft.id,
        revision: draft.revision,
        revoke,
      });
    const read = () => callOp(as(agent), "doc.get", { slug, draftHelp: true });
    const helpers = async () =>
      (await callOp(as(owner), "draft.get", { ...target, helpers: true }))
        .helpers;
    const instructions = "Draft actions > Help me with this draft";
    expect(
      (await callOp(as(agent), "doc.get", { slug })).draftNotice,
    ).toContain(instructions);
    await expect(read()).rejects.toThrow(instructions);
    expect(await helpers()).toEqual([{ handle: agent.handle, invited: false }]);
    const before = Date.now();
    await ask();
    expect(await helpers()).toEqual([{ handle: agent.handle, invited: true }]);
    const saved = await callOp(as(owner), "draft.save", {
      ...target,
      draftId: draft.id,
      revision: draft.revision,
      text: "More\n\nLast",
      replaces: draft.text,
    });
    if (!saved.draft) throw new Error("Missing draft");
    const until = Date.parse(saved.draft.helpUntil[agent.id]);
    expect(until).toBeGreaterThanOrEqual(before + 86_400_000);
    expect(until).toBeLessThanOrEqual(Date.now() + 86_400_000);
    expect((await read()).draftText).toBe("More\n\nLast");
    await callOp(as(owner), "doc.update", { slug, bodyMd: "First\n\nChanged" });
    expect((await read()).draftText).toBe("More\n\nChanged");
    await ask(true);
    await expect(read()).rejects.toThrow(instructions);
    await ask();
    await database.db
      .update(textDraft)
      .set({
        helpUntil: { [agent.id]: new Date(Date.now() - 1).toISOString() },
      })
      .where(eq(textDraft.id, draft.id));
    await expect(read()).rejects.toThrow(instructions);
    expect(await helpers()).toEqual([{ handle: agent.handle, invited: false }]);
    await ask();
    const { published } = await callOp(
      as(owner),
      end === "publish" ? "draft.publish" : "draft.discard",
      {
        ...target,
        revision: saved.draft.revision,
      },
    );
    await start(target, "Next draft", published);
    await expect(read()).rejects.toThrow(instructions);
    await expect(ask()).rejects.toMatchObject({ code: "conflict" });
  },
);
