import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import {
  chore,
  choreAccess,
  choreAgent,
  chorePick,
} from "../src/db/schema-ours.ts";
import { createTestDb, hideProjects } from "../src/db/testing.ts";
import { type Actor, callOp, schema as s } from "../src/index.ts";
import { groupedMcpManifest } from "../src/mcp.ts";
import { manifest } from "../src/ops/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor, member: Actor, agent: Actor;
const as = (actor: Actor) => ({
  db: database.db,
  actor,
  via: "ui" as const,
  now: new Date(),
});
const show = (actor = owner) => callOp(as(actor), "ai.chores", {});
const toggle = (actor: Actor, enabled: boolean) =>
  callOp(as(actor), "ai.chore_switch", { agent: "sun", enabled });
const pick = { agent: "sun", project: "art" };
const save = (picks: { agent: string; project: string | null }[]) =>
  callOp(as(owner), "ai.chore_picks", { picks });
const request = (project?: string) =>
  callOp(as(owner), "ai.chore_request", { agent: "sun", project });
const decide = (id: string, allow: boolean) =>
  callOp(as(member), "ai.chore_decide", { id, allow });
beforeAll(async () => {
  database = await createTestDb();
  const { db } = database;
  await hideProjects(db);
  [owner, member] = await db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "June", handle: "june" },
      { kind: "human", name: "May", handle: "may" },
    ])
    .returning();
  [agent] = await db
    .insert(s.actor)
    .values({ kind: "agent", name: "Sun", handle: "sun", ownerId: member.id })
    .returning();
  await callOp(as(owner), "project.create", { name: "Art", slug: "art" });
  await callOp(as(owner), "project.create", {
    name: "Paint",
    slug: "paint",
    parent: "art",
  });
  await callOp(as(owner), "doc.create", {
    title: "Secret schedule",
    slug: "secret-schedule",
    project: "paint",
  });
  await callOp(as(owner), "group.create", { name: "Team" });
  await callOp(as(owner), "group.member", {
    group: "Team",
    person: "may",
    member: true,
  });
});
afterAll(() => database.close());

it("requires the app and the agent's own person, with no automatic request", async () => {
  expect((await show()).agents).toMatchObject([
    { agent: "sun", enabled: false },
  ]);
  await expect(show(agent)).rejects.toMatchObject({ code: "forbidden" });
  await expect(
    callOp({ ...as(owner), via: "api" }, "ai.chores", {}),
  ).rejects.toMatchObject({ code: "forbidden" });
  await expect(toggle(owner, true)).rejects.toMatchObject({
    code: "forbidden",
  });
  await expect(save([pick])).rejects.toMatchObject({ code: "conflict" });
  await expect(
    callOp(as(member), "ai.chore_picks", { picks: [] }),
  ).rejects.toMatchObject({ code: "forbidden" });
  expect(await database.db.select().from(choreAccess)).toEqual([]);
  expect(JSON.stringify(groupedMcpManifest(manifest))).not.toContain(
    "chore_retry",
  );
  expect(JSON.stringify(groupedMcpManifest(manifest))).not.toContain(
    "chore_switch",
  );
});

it("asks once, supports decline and re-request, and only changes the switch", async () => {
  const opened = await request();
  expect(await request()).toEqual(opened);
  const inbox = await callOp(as(member), "inbox.list", {});
  expect(inbox.find((item) => item.id === opened.cardId)).toMatchObject({
    role: "blocker",
    meta: { id: opened.id },
  });
  await expect(
    callOp(as(member), "inbox.clear", { id: opened.cardId, action: "read" }),
  ).rejects.toMatchObject({ code: "conflict" });
  expect(
    await database.db
      .select()
      .from(s.inboxItem)
      .where(eq(s.inboxItem.action, "chore-access")),
  ).toHaveLength(1);
  await expect(
    callOp(as(owner), "ai.chore_decide", { id: opened.id, allow: true }),
  ).rejects.toMatchObject({ code: "conflict" });
  await decide(opened.id, false);
  expect((await show()).requests).toMatchObject([{ state: "declined" }]);
  expect((await show()).agents[0].enabled).toBe(false);
  await decide((await request()).id, true);
  expect((await show()).agents[0].enabled).toBe(true);
  expect(await database.db.select().from(chorePick)).toEqual([]);
});

it("orders and removes scopes, never names hidden pages, and sends missing human access to Groups", async () => {
  await save([{ ...pick, project: null }, pick]);
  await save([pick, { ...pick, project: null }]);
  const shown = await show();
  expect(shown.picks.map((p) => p.project)).toEqual(["art", null]);
  expect(shown.picks[0]).toMatchObject({
    hidden: 1,
    total: 1,
    warnings: expect.arrayContaining([
      { reason: "person_access", fix: "groups" },
      { reason: "read_only", fix: "may" },
    ]),
  });
  expect(JSON.stringify(shown)).not.toContain("secret-schedule");
  expect(JSON.stringify(shown)).not.toContain("Secret schedule");
  expect((await show(member)).picks).toEqual([]);
  await expect(request("art")).rejects.toMatchObject({ code: "conflict" });
  await save([pick]);
  expect((await show()).picks).toHaveLength(1);
});

it("rechecks access on allow and adds only the requested view rule", async () => {
  const group = (level: "none" | "edit") =>
    callOp(as(owner), "group.project", {
      project: "art",
      group: "Team",
      level,
    });
  await group("edit");
  await callOp(as(member), "access.limit", { agent: "sun", projects: [] });
  expect((await show()).picks[0].requestable).toContain("paint");
  const opened = await request("paint");
  await expect(request("art")).rejects.toMatchObject({ code: "conflict" });
  await group("none");
  expect((await show(member)).requests).toEqual([]);
  expect(await decide(opened.id, true)).toEqual({
    id: opened.id,
    state: "declined",
  });
  await group("edit");
  const stale = await request("paint");
  await group("none");
  await toggle(member, false);
  await decide((await request()).id, true);
  await group("edit");
  expect(
    (await callOp(as(member), "inbox.list", {})).map((item) => item.id),
  ).not.toContain(stale.cardId);
  const fresh = await request("paint");
  await decide(fresh.id, true);
  expect(
    (await callOp(as(member), "access.projects", { agent: "sun" })).chosen,
  ).toEqual([{ project: "paint", level: "view" }]);
  expect((await show()).picks[0].hidden).toBe(0);
  await expect(decide(fresh.id, true)).rejects.toMatchObject({
    code: "conflict",
  });
  await toggle(member, false);
  expect((await show()).picks[0].warnings).toContainEqual({
    reason: "switch_off",
    fix: "may",
  });
  expect(await database.db.select().from(choreAgent)).toMatchObject([
    { enabled: false },
  ]);
});

it.each(["agent", "project"])(
  "clears only the recipient's card after %s deletion",
  async (target) => {
    let opened: Awaited<ReturnType<typeof request>>;
    if (target === "agent") {
      await database.db.insert(s.actor).values({
        kind: "agent",
        name: "Moon",
        handle: "moon",
        ownerId: member.id,
      });
      opened = await callOp(as(owner), "ai.chore_request", { agent: "moon" });
      await callOp(as(member), "agent.delete", { handle: "moon" });
    } else {
      await callOp(as(owner), "project.create", {
        name: "Ink",
        slug: "ink",
        parent: "art",
      });
      opened = await request("ink");
      await callOp(as(owner), "project.delete", { slug: "ink" });
    }
    const { id, cardId } = opened;
    await expect(
      callOp(as(owner), "ai.chore_decide", { id, allow: false }),
    ).rejects.toMatchObject({ code: "conflict" });
    expect(await decide(id, true)).toEqual({ id, state: "declined" });
    expect(
      (await callOp(as(member), "inbox.list", {})).map((item) => item.id),
    ).not.toContain(cardId);
    await expect(decide(id, false)).rejects.toMatchObject({ code: "conflict" });
  },
);

it("does not give the workspace owner another person's personal history", async () => {
  await database.db.insert(chore).values({
    job: "source.voice",
    state: "done",
    agentId: agent.id,
    finishedAt: new Date().toISOString(),
    projects: [],
    subject: {
      kind: "personal",
      source: "sample",
      attempt: "one",
      part: 0,
      person: member.id,
    },
  });
  expect((await show()).work).toEqual([]);
  expect((await show(member)).work).toMatchObject([
    { agent: "sun", job: "source.voice", state: "done" },
  ]);
});

it("approves Collaborate only for the connection on the card", async () => {
  await toggle(member, true);
  const { db } = database;
  const clients = ["north", "south"];
  await db.insert(s.oauthClient).values(
    clients.map((clientId) => ({
      id: clientId,
      clientId,
      name: clientId,
      redirectUris: [],
    })),
  );
  const [north, south] = await db
    .insert(s.agentConnection)
    .values(
      clients.map((clientId) => ({
        agentId: agent.id,
        ownerId: member.id,
        clientId,
        issuedAt: new Date().toISOString(),
        scopes: ["zack:read"],
      })),
    )
    .returning();
  const ask = (connection: string) =>
    callOp(as(owner), "ai.chore_request", { agent: "sun", connection });
  const opened = await ask(north.id);
  expect((await show()).requests).toContainEqual(
    expect.objectContaining({ connection: north.id, state: "requested" }),
  );
  expect(await ask(north.id)).toEqual(opened);
  await expect(ask(south.id)).rejects.toMatchObject({ code: "conflict" });
  const [card] = await db
    .select()
    .from(s.inboxItem)
    .where(eq(s.inboxItem.id, opened.cardId));
  expect(card.title).toContain("north");
  await db
    .update(s.agentConnection)
    .set({ revokedAt: new Date().toISOString() })
    .where(eq(s.agentConnection.id, north.id));
  await expect(decide(opened.id, true)).rejects.toMatchObject({
    code: "conflict",
  });
  await decide(opened.id, false);
  await decide((await ask(south.id)).id, true);
  const rows = await db
    .select()
    .from(s.agentConnection)
    .orderBy(s.agentConnection.clientId);
  expect(rows.map((r) => r.scopes)).toEqual([
    ["zack:read"],
    ["zack:read", "zack:work"],
  ]);
  expect((await show()).agents[0].writable).toBe(true);
});

it("keeps picks and open requests attached to the same agent across a rename", async () => {
  await toggle(member, false);
  const opened = await request();
  const { handle } = await callOp(as(member), "actor.update", {
    handle: "sun",
    newHandle: "star",
  });
  expect(handle).not.toBe(agent.handle);
  expect((await show()).picks).toMatchObject([
    { agent: handle, project: "art" },
  ]);
  expect((await show(member)).requests).toMatchObject([
    { id: opened.id, agent: handle, state: "requested" },
  ]);
  await decide(opened.id, true);
  expect((await show()).picks).toMatchObject([
    { agent: handle, enabled: true },
  ]);
  await callOp(as(owner), "actor.update", { handle, disabled: true });
  await save([{ agent: handle, project: "art" }]);
  expect((await show()).picks[0].warnings).toContainEqual({
    reason: "removed",
    fix: "owner",
  });
  await expect(save([{ agent: handle, project: null }])).rejects.toThrow();
  await save([]);
});
