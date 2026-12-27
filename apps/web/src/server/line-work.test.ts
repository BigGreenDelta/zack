import {
  type Actor,
  callOp,
  EventBus,
  provisionActor,
  schema,
} from "@zack/core";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { eq } from "drizzle-orm";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  lineWork,
  telegramLink,
} from "../../../../packages/core/src/db/schema-ours";
import { lineOpen, unlink } from "../../../../packages/core/src/line";
import { chat, doorOf } from "./line-test";

const state = vi.hoisted(() => ({ runtime: undefined as unknown }));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

let database: Awaited<ReturnType<typeof createTestDb>>;
let bus: EventBus;
let owner: Actor;
let member: Actor;
let credential: string;
let token: string;
let agentId: string;
const home = chat("101");
const peer = chat("202");
const { post, listen } = doorOf(() => ({ db: database.db, bus }));
const bot = (path: string, body: unknown) => post(credential, path, body);
const ctx = (actor: Actor) => ({
  actor,
  db: database.db,
  bus,
  via: "ui" as const,
  now: new Date(),
});
const connect = async (person: Actor, to: typeof home) => {
  const { link } = await callOp(ctx(person), "line.connect", {});
  const result = await bot("link", {
    chat: to,
    code: new URL(link).searchParams.get("start"),
    name: "Account",
  });
  expect(result.status).toBe(200);
  return result.data.settings;
};
const seedGroups = async () => {
  const now = new Date().toISOString();
  await database.db.insert(telegramLink).values(
    ["-11", "-22"].map((chatId) => ({
      kind: "group",
      chatId,
      actorId: owner.id,
      name: "Group title",
      agentId,
      linkedAt: now,
      morning: null,
      placeAt: now,
      placeId: owner.id,
    })),
  );
};
const links = () => database.db.select().from(telegramLink);

beforeEach(async () => {
  vi.stubEnv("BETTER_AUTH_URL", "https://example.test");
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret-00");
  vi.stubEnv("ZACK_LINE_EVENTS", undefined);
  vi.stubEnv("ZACK_LINE_WORK", undefined);
  database = await createTestDb();
  bus = new EventBus();
  const { db } = database;
  state.runtime = { db, bus };
  const users = await db
    .insert(schema.user)
    .values(
      ["owner", "member"].map((id) => ({
        id,
        name: id,
        email: `${id}@example.test`,
      })),
    )
    .returning();
  owner = await provisionActor(db, users[0]);
  member = await provisionActor(db, users[1]);
  await enableTestAreas(db);
  await callOp(ctx(owner), "agent.create", { handle: "desk" });
  token = (
    await callOp(ctx(owner), "token.create", { name: "Test", actor: "desk" })
  ).token;
  const [desk] = await db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "desk"));
  agentId = desk.id;
  credential = (await callOp(ctx(owner), "line.credential", {})).secret;
  await bot("bot", { username: "example_bot" });
}, 60_000);

afterEach(async () => {
  lineOpen.bot?.close();
  for (const stream of lineOpen.agents.values()) stream.close();
  vi.unstubAllEnvs();
  await database.close();
});

it("keeps groups out of private snapshots, settings and answers", async () => {
  const first = await connect(owner, home);
  await seedGroups();
  await bot("settings", { chat: home, set: { morning: "09:30" } });
  const stream = await listen(credential, "stream");
  expect(stream.of("ready")[0].chats).toEqual([home]);
  const agent = await listen(token, "agent/stream?instance=group-test&files=1");
  expect(agent.of("ready")[0].linkId).toBe(first.linkId);
  await post(token, "agent/answer", { text: "private words", ref: "1" });
  await stream.until(() => stream.of("message").length === 1);
  expect(stream.of("message")[0].chat).toEqual(home);
  expect(stream.state.raw).not.toContain("Group title");
  const next = await connect(owner, home);
  expect(next.morning).toBe("09:30");
  expect(next.linkId).not.toBe(first.linkId);
  expect(await links()).toHaveLength(1);
  await seedGroups();
  await unlink(ctx(owner), owner.id, first.linkId);
  expect(await links()).toHaveLength(3);
  await bot("unlink", { chat: home });
  expect(await links()).toEqual([]);
});

it("ends the former owner's groups when a private account changes hands", async () => {
  await connect(owner, home);
  await seedGroups();
  await connect(member, peer);
  await connect(member, home);
  expect(await links()).toMatchObject([
    { kind: "private", actorId: member.id, chatId: home.id },
  ]);
});

it("never treats a group alone as a private link", async () => {
  await seedGroups();
  expect((await callOp(ctx(owner), "line.show", {})).account).toBeNull();
  const agent = await listen(token, "agent/stream?instance=group-test");
  expect(agent.of("ready")[0].linked).toBe(false);
  const answer = await post(token, "agent/answer", {
    text: "private words",
    ref: "1",
  });
  expect(answer.data.linked).toBe(false);
});

const runs = () => database.db.select().from(lineWork);

it("stores one receipt per group and ref, and drops work with either link", async () => {
  const { db } = database;
  await connect(owner, home);
  const { linkId: fromLinkId } = await connect(member, peer);
  await seedGroups();
  const [a, b] = (await links()).filter((row) => row.kind === "group");
  const turn = {
    kind: "group" as const,
    agentId,
    linkId: a.id,
    fromLinkId,
    ref: "42",
    key: "m.42",
    input: { text: "test" },
  };
  const [row] = await db.insert(lineWork).values(turn).returning();
  expect(Date.parse(row.expiresAt) - Date.parse(row.createdAt)).toBeCloseTo(
    86400000,
    -2,
  );
  await expect(db.insert(lineWork).values(turn)).rejects.toThrow();
  await expect(
    db.update(lineWork).set({ doneAt: new Date().toISOString() }),
  ).rejects.toThrow();
  await db.insert(lineWork).values({ ...turn, linkId: b.id });
  await db.delete(telegramLink).where(eq(telegramLink.id, a.id));
  expect(await runs()).toMatchObject([{ linkId: b.id }]);
  await connect(member, peer);
  expect(await runs()).toEqual([]);
});

const setup = { chat: home, group: "-11", agent: "desk", title: "Group title" };
const setupGroup = async (group = setup.group) => {
  const result = await bot("work/link", { ...setup, group });
  expect(result.status, JSON.stringify(result.error)).toBe(200);
  return result.data.link as string;
};
const turn = (link: string, ref = "42") => ({
  chat: peer,
  link,
  ref,
  thread: "5",
  text: "group request",
});
const refuse = async (path: string, body: unknown, reason: string) => {
  const response = await bot(path, body);
  expect(response.error).toMatchObject({ reason });
  expect(JSON.stringify(response.error)).not.toMatch(
    /privateMarker|Group title|group request/,
  );
};
const standIn = () => {
  const notify = vi.fn();
  lineOpen.agents.set(agentId, {
    instance: "group-test",
    events: true,
    close: () => {
      lineOpen.agents.delete(agentId);
    },
    work: { valid: async () => true, notify },
  });
  return notify;
};

it("requires a linked owner and their own connected group listener", async () => {
  await refuse("work/link", setup, "not_linked");
  const { linkId } = await connect(owner, home);
  await refuse("work/link", setup, "no_agent");
  standIn();
  const link = await setupGroup();
  expect(await links()).toContainEqual(
    expect.objectContaining({
      kind: "group",
      id: link,
      morning: null,
      actorId: owner.id,
      agentId,
      name: setup.title,
    }),
  );
  await refuse("work/send", turn(link), "not_linked");
  await connect(member, peer);
  await callOp(ctx(member), "agent.create", { handle: "other" });
  await refuse("work/link", { ...setup, agent: "other" }, "not_yours");
  await refuse(
    "work/link",
    { ...setup, chat: peer, agent: "other" },
    "not_yours",
  );
  await refuse("work/link", { ...setup, agent: "absent" }, "unknown");
  await refuse("work/send", turn(linkId), "unknown");
  await bot("work/unlink", { link: linkId });
  expect(await links()).toHaveLength(3);
  await bot("work/send", turn(link));
  const replacement = await setupGroup();
  expect(replacement).not.toBe(link);
  expect(await runs()).toEqual([]);
  await refuse("work/send", turn(link), "unknown");
  for (const id of [link, replacement, replacement]) {
    expect((await bot("work/unlink", { link: id })).data).toEqual({
      unlinked: true,
    });
  }
  expect(await links()).toHaveLength(2);
});

it("deduplicates concurrent sends by group, erases delivery and retains the receipt", async () => {
  await connect(owner, home);
  await connect(member, peer);
  const notify = standIn();
  const a = await setupGroup();
  const b = await setupGroup("-22");
  const events: unknown[] = [];
  bus.subscribe((event) => events.push(event));
  const input = { ...turn(a), text: "group request Bearer abcdefghijkl" };
  const [one, two] = await Promise.all([
    bot("work/send", input),
    bot("work/send", input),
  ]);
  expect(one.data).toEqual({ run: expect.any(String), online: true });
  expect(two.data).toEqual(one.data);
  expect(notify).toHaveBeenCalledExactlyOnceWith(one.data.run);
  expect(await runs()).toMatchObject([
    { input: { text: "group request [redacted]" }, thread: "5" },
  ]);
  await refuse("work/send", { ...input, chat: home }, "unknown");
  lineOpen.agents.get(agentId)?.close();
  const second = await bot("work/send", turn(b));
  expect(second.data).toEqual({ run: expect.any(String), online: false });
  expect(second.data.run).not.toBe(one.data.run);
  const { run } = one.data;
  const done = async () =>
    expect((await bot("work/done", { run })).data).toEqual({ done: true });
  await done();
  const read = async () => (await runs()).find((row) => row.id === run);
  const receipt = await read();
  expect(receipt).toMatchObject({
    input: null,
    answer: null,
    doneAt: expect.any(String),
  });
  expect(
    Date.parse(receipt?.expiresAt ?? "") - Date.parse(receipt?.doneAt ?? ""),
  ).toBeCloseTo(172800000, -2);
  await done();
  expect(await read()).toEqual(receipt);
  expect((await bot("work/send", input)).data.run).toBe(run);
  expect(events).toEqual([]);
  expect(await database.db.select().from(schema.relayMessage)).toEqual([]);
  await database.db
    .update(lineWork)
    .set({ expiresAt: new Date(0).toISOString() });
  expect((await bot("work/send", input)).data.run).not.toBe(run);
  expect(await runs()).toHaveLength(1);
});

it("rejects unknown fields, bad IDs, oversize bodies and a replaced credential", async () => {
  await connect(owner, home);
  standIn();
  const link = await setupGroup();
  for (const patch of [
    { privateMarker: 1 },
    { group: "11" },
    { group: "-01" },
    { group: "-12345678901234567890" },
    { title: "" },
    { title: "a".repeat(101) },
    { chat: { ...home, privateMarker: true } },
  ])
    await refuse("work/link", { ...setup, ...patch }, "input");
  for (const patch of [
    { thread: "0" },
    { thread: 5 },
    { text: "" },
    { text: "a".repeat(4097) },
    { ref: 12 },
    { ref: "1.1" },
    { ref: "1".repeat(17) },
    { privateMarker: true },
  ])
    await refuse("work/send", { ...turn(link), ...patch }, "input");
  await refuse("work/done", { run: link, privateMarker: true }, "input");
  await refuse("work/unlink", { link, privateMarker: true }, "input");
  await callOp(ctx(owner), "line.credential", {});
  for (const route of ["work/link", "work/unlink", "work/send", "work/done"])
    await refuse(route, setup, "credential");
  expect(await links()).toEqual([]);
});

it("limits waiting turns per group and new refs per asker across groups", async () => {
  await connect(owner, home);
  await connect(member, peer);
  standIn();
  const a = await setupGroup();
  const b = await setupGroup("-22");
  for (let i = 1; i <= 20; i++) {
    const result = await bot("work/send", {
      ...turn(a, String(i)),
      chat: i <= 10 ? peer : home,
    });
    expect(result.status).toBe(200);
  }
  await refuse("work/send", turn(b), "slow_down");
  expect((await bot("work/send", turn(a, "1"))).status).toBe(200);
  await database.db
    .update(lineWork)
    .set({ createdAt: new Date(Date.now() - 61000).toISOString() });
  await refuse("work/send", turn(a), "slow_down");
  expect((await bot("work/send", turn(b))).status).toBe(200);
});
