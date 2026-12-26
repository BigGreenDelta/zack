import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { readAs } from "../src/acl/identity.ts";
import {
  createCrmContact,
  getCrmContact,
  listCrmContacts,
  updateCrmContact,
} from "../src/crm.ts";
import { textDraft } from "../src/db/schema-ours.ts";
import { enableTestAreas } from "../src/db/testing.ts";
import { getFile, storeFile } from "../src/files.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  schema as s,
} from "../src/index.ts";
import { type NoteKind, noteKinds } from "../src/ops/note-drafts.ts";
import { formatResult } from "../src/output.ts";
import { realRules } from "./any-db.ts";

let database: Awaited<ReturnType<typeof realRules>>;
let owner: Actor, peer: Actor, agent: Actor;
let now = Date.parse("2026-11-12T10:00:00Z");
const as = (actor = owner): OpContext => ({
  actor,
  db: database.db,
  via: actor.kind === "agent" ? "mcp" : "ui",
  now: new Date(now++),
});
const project = "garden";
const source = "Old line\nnext line\n\nLast";
const mine = "**First**\nnext line\n\nLast";
const edited = "Old line\nnext line\n\nOther";
const combined = "**First**\nnext line\n\nOther";
const access = async (level: "edit" | "view" | "none") => {
  vi.stubEnv("ZACK_ACL", undefined);
  try {
    await callOp(as(), "group.project", { group: "Gardeners", project, level });
  } finally {
    vi.unstubAllEnvs();
  }
};

beforeAll(async () => {
  database = await realRules();
  const { db } = database;
  await enableTestAreas(db);
  [owner, peer] = await db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", handle: "lee", name: "Lee" },
      { kind: "human", handle: "kai", name: "Kai" },
    ])
    .returning();
  [agent] = await db
    .insert(s.actor)
    .values({ kind: "agent", ownerId: owner.id, handle: "bee", name: "Bee" })
    .returning();
  vi.stubEnv("ZACK_ACL", undefined);
  try {
    await callOp(as(), "project.create", { slug: project, name: "Garden" });
    await callOp(as(), "group.create", { name: "Gardeners" });
    await callOp(as(), "group.member", {
      group: "Gardeners",
      person: "kai",
      member: true,
    });
  } finally {
    vi.unstubAllEnvs();
  }
});
afterAll(() => database.close());

async function make(kind: NoteKind) {
  const title = `Plant seeds ${now}`;
  const ctx = as();
  if (kind === "idea")
    return callOp(ctx, "idea.create", { title, project, notesMd: source });
  if (kind === "contact")
    return createCrmContact(ctx, { project, name: title, notes: source });
  if (kind === "asset")
    return callOp(ctx, "asset.create", {
      title,
      kind: "produkt",
      project,
      notes: source,
    });
  return callOp(ctx, "routine.create", {
    title,
    body: source,
    project,
    assignee: owner.handle,
    time: "11:00",
  });
}
type Target = { kind: NoteKind; id: string };
async function start(target: Target, actor = owner) {
  const result = await callOp(as(actor), "draft.save", {
    ...target,
    replaces: source,
    revision: null,
    text: mine,
  });
  if (result.status !== "saved") throw new Error("Expected a shared draft");
  return result.draft;
}
async function list(actor: Actor, kind: NoteKind) {
  const ctx = as(actor);
  switch (kind) {
    case "idea":
      return callOp(ctx, "idea.list", {});
    case "asset":
      return callOp(ctx, "asset.list", {});
    case "routine":
      return callOp(ctx, "routine.list", {});
    case "contact":
      return readAs(
        ctx,
        async (db) => (await listCrmContacts({ ...ctx, db })).contacts,
      );
  }
}

it.each(noteKinds)(
  "shares, merges and publishes %s without leaking a draft",
  async (kind) => {
    await access("edit");
    const row = await make(kind);
    const id = row.id;
    const target = { kind, id };
    expect(await callOp(as(peer), "draft.get", target)).toEqual({
      published: source,
      draft: null,
    });
    const first = await start(target, peer);
    const changes = await callOp(as(), "draft.changes", target);
    expect(changes.changes.length).toBeGreaterThan(0);
    expect(changes.draft?.text).toBe(mine);
    const record = async (actor: Actor) =>
      (await list(actor, kind)).find((r) => r.id === id);
    expect(await record(peer)).toHaveProperty("sharedDraft", true);
    const seen = await record(agent);
    expect(seen?.draftNotice).toContain("Newer draft by @kai");
    expect(JSON.stringify(seen)).not.toContain("**First**");
    expect(formatResult(`${kind}.list`, [seen], { compact: true })).toContain(
      "Newer draft",
    );
    await expect(callOp(as(agent), "draft.get", target)).rejects.toThrow();
    await expect(
      callOp(as(agent), "draft.publish", {
        ...target,
        revision: first.revision,
      }),
    ).rejects.toThrow();
    const agentCtx = as(agent);
    if (kind === "idea" && "num" in row) {
      const idea = await callOp(agentCtx, "idea.get", { id: row.num });
      expect(idea.notesMd).toBe(source);
      expect(formatResult("idea.get", idea)).toContain("Newer draft");
      await callOp(as(), "idea.update", { id: row.num, notesMd: edited });
    } else if (kind === "asset") {
      const asset = await callOp(agentCtx, "asset.get", { id });
      expect(asset.notes).toBe(source);
      expect(formatResult("asset.get", asset)).toContain("Newer draft");
      await callOp(as(), "asset.update", { id, notes: edited });
    } else if (kind === "contact") {
      const { contact } = await readAs(agentCtx, (db) =>
        getCrmContact({ ...agentCtx, db }, id),
      );
      expect(contact).toMatchObject({
        notes: source,
        draftNotice: expect.stringContaining("Newer draft"),
      });
      await updateCrmContact(agentCtx, id, { notes: edited });
    } else {
      expect(seen).toHaveProperty("body", source);
      const run = await callOp(as(), "routine.run", { id });
      if (!("task" in run)) throw new Error("Expected a run");
      expect((await callOp(as(), "task.get", { id: run.task })).body).toBe(
        source,
      );
      await callOp(as(), "routine.update", { id, body: edited });
    }
    expect(await callOp(as(peer), "draft.get", target)).toMatchObject({
      published: edited,
      draft: { text: combined, clash: false },
    });
    await access("view");
    expect(await record(peer)).not.toHaveProperty("sharedDraft");
    await expect(callOp(as(peer), "draft.get", target)).rejects.toThrow();
    await expect(
      callOp(as(peer), "draft.discard", {
        ...target,
        revision: first.revision,
      }),
    ).rejects.toThrow();
    await access("none");
    expect(await record(peer)).toBeUndefined();
    await expect(callOp(as(peer), "draft.get", target)).rejects.toThrow();
    await access("edit");
    expect(
      await callOp(as(peer), "draft.publish", {
        ...target,
        revision: first.revision,
      }),
    ).toMatchObject({ status: "published", published: combined });
    expect(await callOp(as(), "draft.get", target)).toEqual({
      published: combined,
      draft: null,
    });
    const saved = await callOp(as(), "draft.save", {
      ...target,
      replaces: combined,
      text: "Working",
      revision: null,
    });
    if (!saved.draft) throw new Error("Missing draft");
    await callOp(as(peer), "draft.discard", {
      ...target,
      revision: saved.draft.revision,
    });
    expect(await callOp(as(), "draft.get", target)).toEqual({
      published: combined,
      draft: null,
    });
  },
);

it.each(["task", "project", "decide", "archive"] as const)(
  "publishes the notes with the idea transition to %s",
  async (action) => {
    const idea = await callOp(as(), "idea.create", {
      title: `New plot ${now}`,
      notesMd: source,
      project,
    });
    const target = { kind: "idea" as const, id: idea.id };
    await start(target);
    const id = idea.num;
    if (action === "decide")
      await callOp(as(), "idea.decide", { id, decision: "geparkt" });
    else if (action === "archive") await callOp(as(), "idea.archive", { id });
    else
      await callOp(as(), "idea.promote", {
        id,
        to: action,
        project,
        reason: "anderes",
      });
    expect(await callOp(as(), "draft.get", target)).toEqual({
      draft: null,
      published: mine,
    });
    const [entry] = await callOp(as(), "history.list", { limit: 1 });
    const undo = await callOp(as(), "history.revert", { id: entry.id });
    const restored = await callOp(as(), "idea.get", { id });
    expect(restored).toMatchObject({
      stage: idea.stage,
      archivedAt: null,
      promotedProjectId: null,
      notesMd: mine,
      tasks: [],
    });
    await callOp(as(), "history.revert", { id: undo.id });
    expect((await callOp(as(), "idea.get", { id })).notesMd).toBe(mine);
  },
);

it.each(["contact", "asset"] as const)(
  "explains an oversized %s draft and leaves it unchanged",
  async (kind) => {
    const { id } = await make(kind);
    const target = { kind, id };
    await expect(
      callOp(as(), "draft.save", {
        ...target,
        replaces: source,
        revision: null,
        text: "x".repeat(8001),
      }),
    ).rejects.toMatchObject({
      code: "validation",
      message: "Use at most 8000 characters (received 8001)",
    });
    expect(await callOp(as(), "draft.get", target)).toEqual({
      published: source,
      draft: null,
    });
  },
);

it("publishes merged asset notes as part of archiving", async () => {
  const { id } = await make("asset");
  await start({ kind: "asset", id });
  await callOp(as(), "asset.update", { id, notes: edited });
  const row = await callOp(as(), "asset.archive", { id });
  expect(row).toMatchObject({
    notes: combined,
    textBy: owner.id,
    agentWritten: false,
  });
  expect(row.archivedAt).toBeTruthy();
  expect(
    await database.db.select().from(textDraft).where(eq(textDraft.assetId, id)),
  ).toHaveLength(0);
  const [entry] = await callOp(as(), "history.list", { entityId: id });
  const undo = await callOp(as(), "history.revert", { id: entry.id });
  expect(await callOp(as(), "asset.get", { id })).toMatchObject({
    archivedAt: null,
    notes: combined,
    textBy: owner.id,
    agentWritten: false,
  });
  await callOp(as(), "history.revert", { id: undo.id });
  expect(await callOp(as(), "asset.get", { id })).toMatchObject({
    archivedAt: row.archivedAt,
    notes: combined,
  });
});

it("keeps both asset versions when a clash blocks archiving", async () => {
  const { id } = await make("asset");
  const target = { kind: "asset" as const, id };
  await start(target);
  await callOp(as(), "asset.update", { id, notes: "Changed" });
  await expect(callOp(as(), "asset.archive", { id })).rejects.toMatchObject({
    code: "conflict",
    message: "Resolve the asset notes conflict before archiving.",
  });
  expect(await callOp(as(), "draft.get", target)).toMatchObject({
    published: "Changed",
    draft: { text: mine, clash: true },
  });
});

it("keeps a clash on the idea and refuses to close or publish it", async () => {
  const idea = await callOp(as(), "idea.create", {
    title: "Clash",
    notesMd: source,
    project,
  });
  const target = { kind: "idea" as const, id: idea.id };
  const draft = await start(target);
  await callOp(as(), "idea.update", { id: idea.num, notesMd: "Changed" });
  await expect(
    callOp(as(), "idea.decide", { id: idea.num, decision: "bauen" }),
  ).rejects.toMatchObject({
    code: "conflict",
    message: `Resolve the notes conflict in I-${idea.num} first.`,
  });
  expect(
    await callOp(as(), "draft.publish", {
      ...target,
      revision: draft.revision,
    }),
  ).toMatchObject({ status: "clash", draft: { text: mine } });
});

it("reminds the last editor of all four kinds and hides the cards on lost Edit", async () => {
  await access("edit");
  const ids: string[] = [];
  for (const kind of noteKinds) {
    const { id } = await make(kind);
    const draft = await start({ kind, id }, peer);
    ids.push(draft.id);
    expect(
      await readAs(as(peer), (db) =>
        db.select().from(textDraft).where(eq(textDraft.id, draft.id)),
      ),
    ).toHaveLength(1);
  }
  now += 86400001;
  await callOp({ ...as(), via: "system", memoryModel: null }, "sweep", {});
  const cards = async () =>
    (await callOp(as(peer), "inbox.list", {})).filter((c) =>
      ids.includes(c.id),
    );
  expect(await cards()).toHaveLength(4);
  await access("view");
  expect(await cards()).toHaveLength(0);
});

it("publishes a checklist tick alone and refuses stale or unrelated text", async () => {
  const before = "- [ ] Check tray\n\nPublic";
  const after = "- [x] Check tray\n\nPublic";
  const { id } = await callOp(as(), "asset.create", {
    title: "Checklist",
    kind: "produkt",
    project,
    notes: before,
  });
  const input = {
    id,
    kind: "asset" as const,
    replaces: before,
    text: after.replace("Public", "Private"),
    revision: null,
  };
  for (const checks of [
    { before, after: input.text },
    { before: "Stale", after },
  ]) {
    await expect(
      callOp(as(), "draft.save", { ...input, checks }),
    ).rejects.toMatchObject({ code: "conflict" });
  }
  await callOp(as(), "draft.save", { ...input, checks: { before, after } });
  expect(await callOp(as(), "draft.get", { kind: "asset", id })).toMatchObject({
    published: after,
    draft: { text: input.text, base: after },
  });
});

it.each(noteKinds)(
  "gives files in %s drafts only to editors until publication",
  async (kind) => {
    await access("edit");
    const { id } = await make(kind);
    const file = await storeFile(as(), {
      name: "sketch.png",
      mime: "image/png",
      data: Buffer.from("abc"),
    });
    const target = { kind, id };
    const saved = await callOp(as(), "draft.save", {
      ...target,
      text: `![Sketch](/api/v1/files/${file.id})`,
      replaces: source,
      revision: null,
    });
    if (!saved.draft) throw new Error("Missing draft");
    const open = (actor: Actor) =>
      readAs(as(actor), (db) => getFile({ ...as(actor), db }, file.id));
    await expect(open(peer)).resolves.toMatchObject({ id: file.id });
    await expect(open(agent)).rejects.toMatchObject({ code: "not_found" });
    const revision = saved.draft.revision;
    await expect(
      callOp(as(), "draft.ask", { ...target, revision, agent: agent.handle }),
    ).rejects.toThrow();
    await access("view");
    await expect(open(peer)).rejects.toMatchObject({ code: "not_found" });
    await callOp(as(), "draft.publish", { ...target, revision });
    await expect(open(peer)).resolves.toMatchObject({ id: file.id });
    await access("none");
    await expect(open(peer)).rejects.toMatchObject({ code: "not_found" });
  },
);
