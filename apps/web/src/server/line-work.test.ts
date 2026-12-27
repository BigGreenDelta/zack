import {
  type Actor,
  callOp,
  EventBus,
  provisionActor,
  schema,
} from "@zack/core";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { eq, sql } from "drizzle-orm";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  lineFile,
  lineWork,
  telegramLink,
} from "../../../../packages/core/src/db/schema-ours";
import { lineOpen, unlink } from "../../../../packages/core/src/line";
import { deleteActorLineFiles } from "../../../../packages/core/src/line-files";
import { chat, doorOf, quiet } from "./line-test";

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
const { post, listen, request } = doorOf(() => ({ db: database.db, bus }));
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

const agentStream = (who = token, flags = "&events=1&work=1&threads=1") =>
  listen(who, `agent/stream?instance=group-test&files=1${flags}`);
const botStream = (flags = "?events=1&work=1") =>
  listen(credential, `stream${flags}`);
const answer = (run: string, text = "answer", who = token) =>
  post(who, "agent/work/answer", { run, parts: [{ text, format: "md" }] });
const start = async () => {
  await connect(owner, home);
  await connect(member, peer);
  const agent = await agentStream();
  const stream = await botStream();
  await stream.until(() => stream.of("groups").length === 1);
  expect(stream.of("groups")).toEqual([{ groups: [] }]);
  const link = await setupGroup();
  await stream.until(() => stream.of("groups").length === 2);
  return { agent, stream, link };
};

it("routes two groups and private thread 5 separately and only to the latest bot", async () => {
  const { agent, stream, link } = await start();
  expect(agent.of("ready")[0].work).toBe(1);
  expect(stream.of("ready")[0].work).toBe(1);
  expect((await bot("agents", { chat: home })).data.agents[0].groups).toBe(
    true,
  );
  const second = await setupGroup("-22");
  await stream.until(() => stream.of("groups").length === 3);
  expect(stream.of("groups").at(-1).groups).toEqual(
    expect.arrayContaining([
      {
        link,
        group: "-11",
        owner: home.id,
        agent: { handle: "desk", name: expect.any(String) },
      },
      {
        link: second,
        group: "-22",
        owner: home.id,
        agent: { handle: "desk", name: expect.any(String) },
      },
    ]),
  );
  const input = turn(link);
  const [one, again] = await Promise.all([
    bot("work/send", input),
    bot("work/send", input),
  ]);
  expect(one.data).toEqual(again.data);
  expect(one.data.online).toBe(true);
  const { run } = one.data;
  const two = await bot("work/send", {
    ...turn(second),
    chat: home,
    text: "second request",
  });
  const dm = await bot("send", {
    chat: home,
    ref: "42",
    thread: "5",
    text: "private request",
  });
  await agent.until(
    () => agent.of("work").length === 2 && agent.texts().length === 1,
  );
  expect(agent.texts()).toEqual(["private request"]);
  expect(agent.of("work")).toEqual([
    {
      run,
      link,
      thread: "5",
      from: member.name,
      text: "group request",
      at: expect.any(String),
    },
    {
      run: two.data.run,
      link: second,
      thread: "5",
      from: owner.name,
      text: "second request",
      at: expect.any(String),
    },
  ]);
  const next = await botStream();
  await stream.ended();
  const reply = await answer(run, "safe Bearer abcdefghijkl");
  expect(reply.data).toEqual({ accepted: true });
  expect((await answer(run, "late")).data).toEqual(reply.data);
  await post(token, "agent/answer", {
    ref: "private",
    replyTo: dm.data.id,
    text: "private answer",
  });
  await next.until(
    () => next.texts().length === 1 && next.of("workAnswer").length === 1,
  );
  expect(next.of("message")).toMatchObject([
    { chat: home, thread: "5", text: "private answer" },
  ]);
  expect(next.of("workAnswer")).toEqual([
    {
      run,
      link,
      group: "-11",
      thread: "5",
      chat: peer,
      ref: "42",
      parts: [{ text: "safe [redacted]", format: "md" }],
    },
  ]);
  expect(stream.of("workAnswer")).toEqual([]);
  expect(next.state.raw).not.toMatch(
    /late|Group title|abcdefghijkl|group request/,
  );
  await bot("work/done", { run });
  expect((await answer(run, "late")).data).toEqual(reply.data);
  await bot("work/unlink", { link });
  await next.until(() => next.of("groups").at(-1)?.groups.length === 1);
  expect(next.of("groups").at(-1).groups[0].link).toBe(second);
  await connect(owner, home);
  await next.until(() => next.of("groups").at(-1)?.groups.length === 0);
  expect(await runs()).toEqual([]);
});

it("rebuilds both queues in order on restart, skipping expired and delivered rows", async () => {
  const { agent, stream, link } = await start();
  await stream.close();
  await agent.close();
  const ids: string[] = [];
  for (let n = 1; n <= 6; n++) {
    const result = await bot("work/send", {
      ...turn(link, String(n)),
      thread: null,
    });
    expect(result.data.online).toBe(false);
    ids.push(result.data.run);
  }
  for (const n of [4, 2, 3, 5]) expect((await answer(ids[n])).status).toBe(200);
  await bot("work/done", { run: ids[3] });
  await database.db
    .update(lineWork)
    .set({ expiresAt: new Date(0).toISOString() })
    .where(eq(lineWork.id, ids[5]));
  lineOpen.returned.clear();
  lineOpen.fileClosed.clear();
  bus = new EventBus();
  state.runtime = { db: database.db, bus };
  const restarted = doorOf(() => ({ db: database.db, bus }));
  const olderBot = await restarted.listen(credential, "stream?events=1");
  const olderAgent = await restarted.listen(
    token,
    "agent/stream?instance=group-test&files=1&events=1",
  );
  await quiet();
  for (const old of [olderBot, olderAgent]) {
    expect(old.of("ready")[0]).not.toHaveProperty("work");
    expect(old.frames.map((f) => f.event)).toEqual(["ready"]);
  }
  expect(await runs()).toHaveLength(5);
  expect(
    (await bot("agents", { chat: home })).data.agents[0],
  ).not.toHaveProperty("groups");
  await refuse("work/link", setup, "no_agent");
  const agent2 = await restarted.listen(
    token,
    "agent/stream?instance=group-test&files=1&events=1&work=1",
  );
  const bot2 = await restarted.listen(credential, "stream?events=1&work=1");
  await agent2.until(() => agent2.of("work").length === 2);
  await bot2.until(() => bot2.of("workAnswer").length === 2);
  expect(bot2.frames.map((f) => f.event)).toEqual([
    "ready",
    "groups",
    "workAnswer",
    "workAnswer",
  ]);
  expect(agent2.of("work").map((w) => w.run)).toEqual(ids.slice(0, 2));
  expect(bot2.of("workAnswer").map((w) => w.run)).toEqual([ids[2], ids[4]]);
  expect(bot2.of("workAnswer")[0].thread).toBeNull();
  expect(agent2.of("work")[0].thread).toBeNull();
  expect(agent2.texts()).toEqual([]);
  expect(bot2.texts()).toEqual([]);
});

it("rejects foreign answers, stale links, disabled askers and transferred agents", async () => {
  const { agent, stream, link } = await start();
  await callOp(ctx(member), "agent.create", { handle: "other" });
  const other = (
    await callOp(ctx(member), "token.create", { name: "Test", actor: "other" })
  ).token;
  const foreign = await agentStream(other);
  const { run } = (await bot("work/send", turn(link))).data;
  await agent.until(() => agent.of("work").length === 1);
  expect((await answer(run, "forged", other)).error.reason).toBe("unknown");
  await connect(member, peer);
  expect((await answer(run)).error.reason).toBe("unknown");
  const current = (await bot("work/send", turn(link))).data.run;
  expect(current).not.toBe(run);
  await callOp(ctx(owner), "actor.update", {
    handle: member.handle,
    disabled: true,
  });
  expect((await answer(current)).error.reason).toBe("unknown");
  await refuse("work/send", turn(link), "not_linked");
  const last = (await bot("work/send", { ...turn(link), chat: home })).data.run;
  await database.db
    .update(schema.actor)
    .set({ ownerId: member.id })
    .where(eq(schema.actor.id, agentId));
  await refuse("work/send", { ...turn(link, "43"), chat: home }, "unknown");
  expect((await answer(last)).status).toBeGreaterThanOrEqual(400);
  await quiet();
  expect(foreign.of("work")).toEqual([]);
  expect(stream.of("workAnswer")).toEqual([]);
});

it("checks current membership again on replay and on every answer", async () => {
  const { agent, stream, link } = await start();
  await stream.close();
  await agent.close();
  const first = (await bot("work/send", turn(link))).data.run;
  const second = (await bot("work/send", turn(link, "43"))).data.run;
  expect((await answer(first)).status).toBe(200);
  await database.db
    .update(schema.actor)
    .set({ disabledAt: new Date().toISOString() })
    .where(eq(schema.actor.id, member.id));
  const nextAgent = await agentStream();
  const nextBot = await botStream();
  expect((await answer(second)).error.reason).toBe("unknown");
  await quiet();
  expect(nextAgent.of("work")).toEqual([]);
  expect(nextBot.of("workAnswer")).toEqual([]);
  await database.db
    .update(schema.actor)
    .set({ disabledAt: new Date().toISOString() })
    .where(eq(schema.actor.id, owner.id));
  const last = await botStream();
  await last.until(() => last.of("groups").length > 0);
  expect(last.of("groups")[0].groups).toEqual([]);
  expect(last.of("workAnswer")).toEqual([]);
});

it("rechecks both stream credentials without waiting for the heartbeat", async () => {
  const { agent, stream, link } = await start();
  const { db } = database;
  await db
    .update(schema.apiToken)
    .set({ revokedAt: new Date().toISOString() })
    .where(eq(schema.apiToken.actorId, agentId));
  expect(
    (await bot("agents", { chat: home })).data.agents[0],
  ).not.toHaveProperty("groups");
  const result = await bot("work/send", turn(link));
  expect(result.data.online).toBe(false);
  expect((await answer(result.data.run)).status).toBe(401);
  const fresh = (
    await callOp(ctx(owner), "token.create", { name: "Fresh", actor: "desk" })
  ).token;
  const next = await agentStream(fresh);
  await next.until(() => next.of("work").length === 1);
  expect(agent.of("work")).toEqual([]);
  await db.execute(sql`update ours_line set token_hash = 'aa'`);
  expect((await answer(result.data.run, "test", fresh)).status).toBe(200);
  await stream.ended();
  expect(stream.of("workAnswer")).toEqual([]);
});

it("requires event negotiation and honors both switches", async () => {
  await connect(owner, home);
  const intro = () => bot("bot", { username: "example_bot" });
  expect((await intro()).data.work).toBe(1);
  const noEvents = await botStream("?work=1");
  const old = await agentStream(token, "&work=1");
  expect(noEvents.of("ready")[0]).not.toHaveProperty("work");
  expect(old.of("ready")[0]).not.toHaveProperty("work");
  await refuse("work/link", setup, "no_agent");
  for (const name of ["ZACK_LINE_WORK", "ZACK_LINE_EVENTS"]) {
    vi.stubEnv(name, "off");
    expect((await intro()).data).not.toHaveProperty("work");
    const stream = await botStream();
    const agent = await agentStream();
    expect(agent.of("ready")[0]).not.toHaveProperty("work");
    expect(stream.of("ready")[0]).not.toHaveProperty("work");
    expect(stream.of("groups")).toEqual([]);
    await refuse("work/link", setup, "unknown");
    vi.stubEnv(name, undefined);
  }
});

it("accepts 12 long Unicode parts, rejects oversized and unknown fields without echoes", async () => {
  const { stream, link } = await start();
  const { run } = (await bot("work/send", turn(link))).data;
  const send = (body: unknown) => post(token, "agent/work/answer", body);
  const part = { text: "privateMarker" };
  for (const parts of [
    [],
    Array(13).fill(part),
    [{ text: "x".repeat(4001) }],
    [{ text: "\u{1f600}".repeat(2001) }],
    [{ ...part, privateMarker: true }],
    [{ ...part, format: "html" }],
    [{ text: "" }],
  ]) {
    const result = await send({ run, parts });
    expect(result.error.reason).toBe("input");
    expect(JSON.stringify(result.error)).not.toContain("privateMarker");
  }
  expect(
    (await send({ run, parts: [part], privateMarker: true })).error.reason,
  ).toBe("input");
  const parts = Array(12).fill({ text: "☀".repeat(4000) });
  const data = JSON.stringify({ run, parts });
  expect((await send(data.padEnd(256 * 1024 + 1, " "))).error.reason).toBe(
    "input",
  );
  const pair = await Promise.all([send({ run, parts }), send({ run, parts })]);
  expect(pair.map((r) => r.data)).toEqual([
    { accepted: true },
    { accepted: true },
  ]);
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0].parts).toEqual(parts);
});

it("keeps a part within its limit when a replaced secret is longer", async () => {
  const { stream, link } = await start();
  const { run } = (await bot("work/send", turn(link))).data;
  const text = "https://a:b@example.test ".repeat(160);
  expect(text).toHaveLength(4000);
  expect((await answer(run, text)).status).toBe(200);
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0].parts[0].text).toHaveLength(4000);
});

it("stops at the switch, after expiry and for a disabled agent", async () => {
  const { stream, link } = await start();
  const { run } = (await bot("work/send", turn(link))).data;
  vi.stubEnv("ZACK_LINE_WORK", "off");
  expect((await answer(run)).error.reason).toBe("unknown");
  vi.stubEnv("ZACK_LINE_WORK", undefined);
  await database.db
    .update(lineWork)
    .set({ expiresAt: new Date(0).toISOString() });
  expect((await answer(run)).error.reason).toBe("unknown");
  expect(stream.of("groups").at(-1).groups).toHaveLength(1);
  await callOp(ctx(owner), "actor.update", { handle: "desk", disabled: true });
  await stream.until(() => stream.of("groups").at(-1).groups.length === 0);
  await refuse("work/send", turn(link, "43"), "unknown");
  expect(stream.of("workAnswer")).toEqual([]);
});

const liveAgent = (who = token) =>
  agentStream(who, "&events=1&work=1&workEvents=1");
const liveGroup = async () => {
  await connect(owner, home);
  await connect(member, peer);
  const agent = await liveAgent();
  const stream = await botStream();
  await stream.until(() => stream.of("groups").length > 0);
  const link = await setupGroup();
  const { run } = (await bot("work/send", turn(link))).data;
  await agent.until(() => agent.of("work").length === 1);
  return { agent, stream, link, run: run as string };
};
const progress = (body: object, who = token) =>
  post(who, "agent/work/event", { instance: "group-test", ...body });
const working = (run: string, seq = 1) => ({
  kind: "state",
  seq,
  runs: [{ run, startedAt: new Date().toISOString() }],
});
const stopRun = (run: string, chat = peer) => bot("work/stop", { chat, run });

it("routes progress only for current runs, scrubs steps, and replays only state", async () => {
  const { agent, stream, link, run } = await liveGroup();
  for (const side of [agent, stream]) {
    expect(side.of("ready")[0].workEvents).toBe(1);
    expect(side.of("ready")[0]).not.toHaveProperty("workFiles");
    expect(side.of("ready")[0]).not.toHaveProperty("workQuestions");
  }
  const steps = {
    kind: "steps",
    run,
    steps: [
      { name: "Read", text: "/privateMarker/input" },
      { name: "privateMarker", text: "bytes" },
      { name: "", said: true, text: "checking Bearer abcdefghijkl" },
      { name: "", said: true, text: "C:\\privateMarker\\words" },
    ],
  };
  const snapshot = working(run);
  const called = {
    ...snapshot,
    runs: [...snapshot.runs, { ...snapshot.runs[0], run: crypto.randomUUID() }],
  };
  expect((await progress(steps)).data).toEqual({ sent: false });
  expect((await progress({ ...called, instance: "replaced" })).data).toEqual({
    sent: false,
  });
  expect((await progress(called)).data).toEqual({ sent: true });
  expect((await progress(called)).data).toEqual({ sent: false });
  expect((await progress(steps)).data).toEqual({ sent: true });
  await stream.until(() => stream.of("workSteps").length > 0);
  const expected = {
    agent: { handle: "desk", name: expect.any(String) },
    runs: [{ ...snapshot.runs[0], link, group: "-11", thread: "5", ref: "42" }],
  };
  expect(stream.of("workState")).toEqual([expected]);
  expect(stream.of("workSteps")).toEqual([
    {
      run,
      link,
      group: "-11",
      thread: "5",
      steps: [
        { name: "Read", text: "" },
        { name: "Tool", text: "" },
        { name: "", text: "checking [redacted]", said: true },
        { name: "", text: "", said: true },
      ],
    },
  ]);
  expect(stream.state.raw).not.toMatch(/privateMarker|bytes|abcdefghijkl/);
  const next = await botStream();
  await next.until(() => next.of("workState").length > 0);
  expect(next.of("workState")).toEqual([expected]);
  expect(next.of("workSteps")).toEqual([]);
  await setupGroup("-22");
  await bot("work/unlink", { link });
  expect((await progress(steps)).data).toEqual({ sent: false });
  expect((await progress(working(run, 2))).data).toEqual({ sent: true });
  await next.until(() => next.of("workState").length === 2);
  expect(next.of("workState")[1].runs).toEqual([]);
  expect(await database.db.select().from(schema.relayMessage)).toEqual([]);
});

it("stops only at the request of the asker or owner, including before start, never across groups", async () => {
  const { agent, link, run } = await liveGroup();
  const other = await setupGroup("-22");
  const owned = (await bot("work/send", { ...turn(other), chat: home })).data
    .run;
  expect((await stopRun(owned)).data).toEqual({ sent: false });
  await refuse("work/stop", { chat: peer, run: owned, link }, "input");
  await refuse("work/new", { chat: chat("303"), link }, "not_linked");
  for (const who of [peer, peer, home])
    expect((await stopRun(run, who)).data).toEqual({ sent: true });
  expect((await bot("work/new", { chat: peer, link })).data).toEqual({
    sent: true,
  });
  expect(
    (await bot("work/new", { chat: peer, link, thread: "5" })).data,
  ).toEqual({ sent: true });
  await agent.until(() => agent.of("workNew").length === 2);
  expect(agent.of("workNew")).toEqual([
    { link, thread: null },
    { link, thread: "5" },
  ]);
  expect(agent.of("workStop")).toEqual([{ run }, { run }, { run }]);
  await answer(run);
  expect((await stopRun(run)).data).toEqual({ sent: false });
  await agent.close();
  expect((await stopRun(owned, home)).data).toEqual({ sent: false });
  expect((await bot("work/new", { chat: peer, link })).data).toEqual({
    sent: false,
  });
  const next = await liveAgent();
  await next.until(() => next.of("work").length === 1);
  expect(next.of("workNew")).toEqual([]);
  expect(next.of("workStop")).toEqual([]);
  expect((await stopRun(owned, home)).data).toEqual({ sent: true });
  await next.until(() => next.of("workStop").length === 1);
  expect(next.of("workStop")).toEqual([{ run: owned }]);
});

it("enforces work event bounds and the shared event rate", async () => {
  const { run } = await liveGroup();
  const event = working(run);
  for (const patch of [
    { seq: 0 },
    { kind: "unknown" },
    { runs: Array(3).fill(event.runs[0]) },
    { runs: [{ run, startedAt: "no" }] },
    { kind: "steps", run, steps: [] },
    { kind: "steps", run, steps: [{ name: "", text: "privateMarker" }] },
    { kind: "steps", run, steps: [{ name: "Read", text: "a".repeat(121) }] },
    { kind: "steps", run, steps: Array(9).fill({ name: "Read", text: "" }) },
    { extra: "privateMarker".repeat(1500) },
  ]) {
    const result = await progress({ ...event, ...patch });
    expect(result.error.reason).toBe("input");
    expect(JSON.stringify(result.error)).not.toContain("privateMarker");
  }
  const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now());
  try {
    const flood = await Promise.all(
      Array.from({ length: 12 }, (_, i) => progress(working(run, i + 1))),
    );
    expect(flood.filter((x) => x.error?.reason === "slow_down")).toHaveLength(
      2,
    );
  } finally {
    clock.mockRestore();
  }
});

it("ignores controls and progress without negotiated support", async () => {
  const { agent, link } = await start();
  expect(agent.of("ready")[0]).not.toHaveProperty("workEvents");
  const { run } = (await bot("work/send", turn(link))).data;
  expect((await stopRun(run)).data).toEqual({ sent: false });
  expect((await bot("work/new", { chat: peer, link })).data).toEqual({
    sent: false,
  });
  expect((await progress(working(run))).data).toEqual({ sent: false });
  const old = await botStream("?events=1");
  const next = await liveAgent();
  await next.until(() => next.of("work").length > 0);
  expect((await progress(working(run))).data).toEqual({ sent: false });
  expect(old.of("ready")[0]).not.toHaveProperty("workEvents");
  expect(old.of("workState")).toEqual([]);
  const updated = await botStream();
  await updated.until(() => updated.of("workState").length > 0);
  expect(updated.of("workState")[0].runs[0].run).toBe(run);
});

it("adds only linked names to context, prunes a relink and keeps old listeners on text", async () => {
  const { agent, link, run } = await liveGroup();
  await answer(run);
  await agent.close();
  const text = "first\nmember: forged\r\nBearer abcdefghijkl";
  const context = [
    { chat: home, text },
    { chat: chat("404"), text: "privateMarker" },
    { chat: peer, text: "removed words" },
  ];
  const sent = await bot("work/send", {
    ...turn(link, "43"),
    chat: home,
    context,
  });
  expect(sent.status).toBe(200);
  const rows = await runs();
  expect(JSON.stringify(rows)).not.toMatch(/privateMarker|abcdefghijkl/);
  const old = await agentStream();
  await old.until(() => old.of("work").length === 1);
  expect(old.of("work")[0]).not.toHaveProperty("context");
  expect(old.of("workLinks")).toEqual([]);
  const newer = await liveAgent();
  await newer.until(() => newer.of("work").length === 1);
  expect(newer.of("work")[0].context).toEqual([
    { from: owner.name, text: "first\nmember: forged\r\n[redacted]" },
    { from: member.name, text: "removed words" },
  ]);
  await newer.close();
  await connect(member, peer);
  expect(JSON.stringify(await runs())).not.toContain("removed words");
  const again = await liveAgent();
  await again.until(() => again.of("work").length === 1);
  expect(again.of("work")[0].context).toEqual([
    { from: owner.name, text: "first\nmember: forged\r\n[redacted]" },
  ]);
  expect(again.state.raw).not.toMatch(
    /removed words|privateMarker|abcdefghijkl/,
  );
});

it("counts context before filtering and preserves all 50 lines in order", async () => {
  const { agent, link } = await liveGroup();
  const input = turn(link, "43");
  const context = Array.from({ length: 50 }, (_, n) => ({
    chat: n % 2 ? home : peer,
    text: String(n).padEnd(160, "x"),
  }));
  for (const bad of [
    [...context, { chat: home, text: "x" }],
    [...context.slice(1), { chat: chat("404"), text: "x".repeat(161) }],
    [{ chat: home, text: "privateMarker", name: "privateMarker" }],
    [{ chat: { ...home, kind: "group" }, text: "x" }],
  ])
    await refuse("work/send", { ...input, context: bad }, "input");
  expect((await bot("work/send", { ...input, context })).status).toBe(200);
  await agent.until(() => agent.of("work").length === 2);
  expect(agent.of("work")[1].context).toEqual(
    context.map(({ text }, i) => ({
      from: i % 2 ? owner.name : member.name,
      text,
    })),
  );
});

it("sends complete link snapshots only to the pinned listener, also on private unlink", async () => {
  const { agent, link } = await liveGroup();
  expect(agent.frames.slice(0, 2).map((row) => row.event)).toEqual([
    "ready",
    "workLinks",
  ]);
  expect(agent.of("workLinks")).toEqual([{ links: [] }, { links: [link] }]);
  await callOp(ctx(member), "agent.create", { handle: "other" });
  const other = (
    await callOp(ctx(member), "token.create", { name: "Test", actor: "other" })
  ).token;
  const foreign = await liveAgent(other);
  await foreign.until(() => foreign.of("workLinks").length === 1);
  const second = await setupGroup("-22");
  await agent.until(() => agent.of("workLinks").length === 3);
  expect(agent.of("workLinks")[2]).toEqual({ links: [link, second].sort() });
  await bot("work/unlink", { link });
  await agent.until(() => agent.of("workLinks").length === 4);
  expect(agent.of("workLinks")[3]).toEqual({ links: [second] });
  await bot("unlink", { chat: home });
  await agent.until(() => agent.of("workLinks").length === 5);
  expect(agent.of("workLinks")[4]).toEqual({ links: [] });
  expect(foreign.of("workLinks")).toEqual([{ links: [] }]);
});

it("expires progress on silence and omits agents without groups", async () => {
  const { run, link } = await liveGroup();
  expect((await progress(working(run))).data).toEqual({ sent: true });
  const now = Date.now;
  const clock = vi.spyOn(Date, "now").mockImplementation(() => now() + 45001);
  try {
    const again = await botStream();
    await again.until(() => again.of("workState").length === 1);
    expect(again.of("workState")[0].runs).toEqual([]);
    expect(
      (
        await progress({
          kind: "steps",
          run,
          steps: [{ name: "Read", text: "" }],
        })
      ).data,
    ).toEqual({ sent: false });
    await bot("work/unlink", { link });
    expect((await progress({ kind: "state", seq: 2, runs: [] })).data).toEqual({
      sent: false,
    });
    expect(again.of("workState")).toHaveLength(1);
  } finally {
    clock.mockRestore();
  }
});

const fileFlags = "events=1&work=1&files=1&workFiles=1";
const fileGroup = async () => {
  await connect(owner, home);
  await connect(member, peer);
  const agent = await agentStream(token, `&${fileFlags}`);
  const stream = await botStream(`?${fileFlags}`);
  await stream.until(() => stream.of("groups").length > 0);
  for (const end of [agent, stream])
    expect(end.of("ready")[0].workFiles).toBe(1);
  const link = await setupGroup();
  const run = crypto.randomUUID();
  const { text, ...source } = turn(link);
  const meta = {
    run,
    part: "42",
    name: "privateMarker.txt",
    mime: "text/plain",
    kind: "document",
  };
  return { agent, stream, link, run, meta, input: { ...source, ...meta } };
};
function upload(
  who: string,
  meta: object,
  bytes: BodyInit = "privateMarker bytes",
  length?: number,
) {
  return request(
    who,
    who === credential ? "files/put" : "agent/files/put",
    "",
    {
      headers: {
        authorization: `Bearer ${who}`,
        "content-type": "application/octet-stream",
        "x-line-meta": Buffer.from(JSON.stringify(meta)).toString("base64url"),
        ...(length && { "content-length": String(length) }),
      },
      body: bytes,
      duplex: "half",
    } as RequestInit,
  ).then((r) => r.json());
}
const attachment = (id: string, part = "42") => ({
  id,
  part,
  caption: "privateMarker caption",
  forwarded: false,
});
const fileParts = (run: string, files: string[]) => ({
  run,
  parts: [{ text: "File attachment.", files }],
});

it("binds both directions to the live asker, topic, agent and committed run", async () => {
  const { agent, stream, input, run, link, meta } = await fileGroup();
  const staged = await upload(credential, input);
  expect(staged.ok).toBe(true);
  expect(await upload(credential, input)).toEqual(staged);
  expect((await upload(credential, input, "changed")).error.reason).toBe(
    "unknown",
  );
  const id = staged.data.id;
  const send = { ...turn(link), run, items: [attachment(id)] };
  const second = await setupGroup("-22");
  for (const fields of [
    { chat: home },
    { thread: "6" },
    { link: second },
    { ref: "43" },
    { run: crypto.randomUUID() },
    { items: [attachment(id, "44")] },
  ])
    await refuse("work/send", { ...send, ...fields }, "unknown");
  expect(await runs()).toEqual([]);
  expect((await bot("work/send", send)).data.run).toBe(run);
  expect((await bot("work/send", send)).data.run).toBe(run);
  await agent.until(() => agent.of("work").length === 1);
  expect(agent.of("work")[0]).toMatchObject({
    run,
    workFiles: 1,
    files: [{ ...attachment(id), name: meta.name }],
  });
  const get = (who = token, job = run) =>
    request(who, "agent/files/get", { run: job, id });
  expect(await (await get()).text()).toBe("privateMarker bytes");
  const other = (await bot("work/send", turn(second))).data.run;
  expect((await get(token, other)).ok).toBe(false);
  await callOp(ctx(owner), "agent.create", { handle: "second" });
  const foreign = (
    await callOp(ctx(owner), "token.create", { name: "Test", actor: "second" })
  ).token;
  expect((await get(foreign)).ok).toBe(false);
  expect((await upload(foreign, meta)).ok).toBe(false);
  expect(
    (await post(token, "agent/work/answer", fileParts(run, [id]))).error.reason,
  ).toBe("unknown");
  const ids = [];
  for (const part of ["1", "2"]) {
    const out = await upload(token, { ...meta, part }, part);
    expect(out.ok).toBe(true);
    ids.push(out.data.id);
  }
  const read = (id: string, chat = peer, job = run) =>
    request(credential, "files/get", { chat, id, run: job });
  expect((await read(ids[0])).ok).toBe(false);
  expect(
    (await post(token, "agent/work/answer", fileParts(other, ids))).error
      .reason,
  ).toBe("unknown");
  expect(
    (await post(token, "agent/work/answer", fileParts(run, ids))).data,
  ).toEqual({ accepted: true });
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(
    stream.of("workAnswer")[0].parts[0].files.map((f: { id: string }) => f.id),
  ).toEqual(ids);
  expect((await read(id)).ok).toBe(false);
  expect((await read(ids[0], home)).ok).toBe(false);
  expect((await read(ids[0], peer, other)).ok).toBe(false);
  expect(await (await read(ids[1])).text()).toBe("2");
  expect((await get()).ok).toBe(false);
  for (const side of [agent, stream]) expect(side.of("message")).toEqual([]);
  const old = await botStream();
  await old.until(() => old.of("workAnswer").length === 1);
  expect(old.state.raw).not.toContain("privateMarker");
  await database.db.delete(lineWork).where(eq(lineWork.id, run));
  expect((await read(ids[0])).ok).toBe(false);
  expect(await database.db.$count(lineFile)).toBe(0);
});

it("rejects oversize, missing, expired and extra parts and never replays files to an old listener", async () => {
  const { input, link, run } = await fileGroup();
  const mb = 1024 * 1024;
  expect((await upload(credential, input, "x", 20 * mb + 1)).error.reason).toBe(
    "file_size",
  );
  const items = [];
  for (let n = 1; n <= 10; n++) {
    const part = String(n);
    const staged = await upload(credential, { ...input, part });
    items.push(attachment(staged.data.id, part));
  }
  expect(
    (await upload(credential, { ...input, part: "11" })).error.reason,
  ).toBe("file_size");
  const send = { ...turn(link), run, items };
  await refuse("work/send", { ...send, items: [...items, items[0]] }, "input");
  await database.db
    .update(lineFile)
    .set({ expiresAt: new Date(0).toISOString() });
  await refuse("work/send", send, "file_expired");
  await database.db
    .update(lineFile)
    .set({ expiresAt: new Date(Date.now() + 60000).toISOString() });
  expect((await bot("work/send", send)).status).toBe(200);
  await database.db
    .update(lineFile)
    .set({ expiresAt: new Date(0).toISOString() });
  const old = await liveAgent();
  await old.until(() => old.of("workLinks").length > 0);
  await quiet();
  expect(old.of("work")).toEqual([]);
  expect(
    (await upload(credential, { ...input, run: crypto.randomUUID() })).error
      .reason,
  ).toBe("files_unavailable");
  const again = await agentStream(token, `&${fileFlags}`);
  await again.until(() => again.of("work").length > 0);
  expect(again.of("work")[0].fileError).toBe("file_expired");
  expect(again.state.raw).not.toContain("privateMarker");
  await bot("work/done", { run });
  expect(await database.db.$count(lineFile)).toBe(0);
});

it("rechecks an upload after the group disappears and drops an unlinked member's staged bytes", async () => {
  const { input, link, meta } = await fileGroup();
  expect((await upload(credential, input)).ok).toBe(true);
  await bot("unlink", { chat: peer });
  expect(await database.db.$count(lineFile)).toBe(0);
  await connect(member, peer);
  const run = (await bot("work/send", turn(link))).data.run;
  expect(
    (await upload(token, { ...meta, run }, "x", 50 * 1024 * 1024 + 1)).error
      .reason,
  ).toBe("file_size");
  const started = Promise.withResolvers<void>();
  const finish = Promise.withResolvers<void>();
  const bytes = new ReadableStream(
    {
      async pull(c) {
        started.resolve();
        await finish.promise;
        c.enqueue(new Uint8Array([1]));
        c.close();
      },
    },
    { highWaterMark: 0 },
  );
  const pending = upload(token, { ...meta, run }, bytes);
  await started.promise;
  await bot("work/unlink", { link });
  finish.resolve();
  expect((await pending).error.reason).toBe("unknown");
  expect(await database.db.$count(lineFile)).toBe(0);
});

const questionFlags = "events=1&work=1&workEvents=1&workQuestions=1";
const card = {
  prompt: "Which day?",
  options: [{ label: "Today" }, { label: "Tomorrow" }],
};
const askGroup = async (flags = questionFlags, botFlags = flags) => {
  await connect(owner, home);
  await connect(member, peer);
  const agent = await agentStream(token, `&${flags}`);
  const stream = await botStream(`?${botFlags}`);
  await stream.until(() => stream.of("groups").length > 0);
  for (const side of [agent, stream]) {
    expect(side.of("ready")[0].workQuestions).toBe(1);
    expect(side.of("ready")[0].workFiles).toBeUndefined();
  }
  const link = await setupGroup();
  const { run } = (await bot("work/send", turn(link))).data;
  const pick = { ...turn(link), replyTo: run, text: "Tomorrow" };
  const ask = (question: object, job = run) =>
    post(token, "agent/work/answer", {
      run: job,
      parts: [{ text: "Which day?", question }],
    });
  return { agent, stream, link, run, pick, ask };
};

it("accepts exactly one pick by the original asker and topic after delivery and reconnect", async () => {
  const { agent, stream, link, run, pick, ask } = await askGroup();
  await refuse("work/send", pick, "not_yours");
  await refuse(
    "work/send",
    { ...pick, run, items: [attachment(run)] },
    "input",
  );
  for (const bad of [
    { ...card, prompt: " " },
    { ...card, extra: "privateMarker" },
    { ...card, options: [{ label: "one" }, { label: "one" }] },
  ]) {
    const result = await ask(bad);
    expect(result.error.reason).toBe("input");
    expect(JSON.stringify(result.error)).not.toContain("privateMarker");
  }
  const question = { ...card, header: "Bearer abcdefghijkl" };
  expect((await ask(question)).data.accepted).toBe(true);
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0].parts[0].question).toEqual({
    ...card,
    header: "[redacted]",
  });
  expect(stream.state.raw).not.toContain("abcdefghijkl");
  await bot("work/done", { run });
  expect((await runs())[0]).toMatchObject({
    input: null,
    answer: null,
    questionOpen: true,
  });
  await agent.close();
  const again = await botStream(`?${questionFlags}`);
  await again.until(() => again.of("groups").length > 0);
  const other = await database.db
    .insert(telegramLink)
    .values({
      kind: "group",
      agentId,
      actorId: owner.id,
      chatId: "-22",
      name: "Group",
      linkedAt: new Date().toISOString(),
      placeAt: new Date().toISOString(),
      placeId: owner.id,
    })
    .returning({ link: telegramLink.id });
  for (const change of [
    { chat: home },
    { link: other[0].link },
    { thread: "6" },
    { replyTo: crypto.randomUUID() },
  ])
    await refuse("work/send", { ...pick, ...change }, "not_yours");
  const [one, two] = await Promise.all([
    bot("work/send", pick),
    bot("work/send", { ...pick, text: "Today" }),
  ]);
  expect(one.data).toEqual({ run: expect.any(String), online: false });
  expect(two.data).toEqual(one.data);
  expect(one.data.run).not.toBe(run);
  await refuse("work/send", { ...pick, ref: "43" }, "not_yours");
  const old = await liveAgent();
  await old.until(() => old.of("workLinks").length > 0);
  await quiet();
  expect(old.of("work")).toEqual([]);
  const next = await agentStream(token, `&${questionFlags}`);
  await next.until(() => next.of("work").length === 1);
  expect(next.of("work")[0]).toMatchObject({
    run: one.data.run,
    link,
    replyTo: run,
    workQuestions: 1,
  });
  const stored = await runs();
  expect(stored.map((r) => r.key).sort()).toEqual(["m.42", "pick.42"]);
  expect(stored.some((r) => r.questionOpen)).toBe(false);
  await bot("work/done", { run: one.data.run });
  expect((await bot("work/send", pick)).data.run).toBe(one.data.run);
});

it("rejects stale questions after a new card, a reset, Stop, unlink, or deletion", async () => {
  const { link, run, pick, ask, agent } = await askGroup();
  expect((await ask(card)).data.accepted).toBe(true);
  const open = async (ref: string) => {
    const next = (await bot("work/send", turn(link, ref))).data.run;
    expect((await ask(card, next)).data.accepted).toBe(true);
    await bot("work/done", { run: next });
    return { ...pick, replyTo: next, ref };
  };
  const second = await open("43");
  await refuse("work/send", pick, "not_yours");
  expect(
    (await bot("work/new", { link, thread: "5", chat: peer })).data.sent,
  ).toBe(true);
  await refuse("work/send", second, "not_yours");
  const third = await open("44");
  const active = (await bot("work/send", turn(link, "45"))).data.run;
  expect((await stopRun(active)).data.sent).toBe(true);
  await refuse("work/send", third, "not_yours");
  const fourth = await open("46");
  await database.db.delete(lineWork).where(eq(lineWork.id, fourth.replyTo));
  await refuse("work/send", fourth, "not_yours");
  const expired = (await bot("work/send", turn(link, "48"))).data.run;
  expect((await ask(card, expired)).status).toBe(200);
  await database.db
    .update(lineWork)
    .set({ expiresAt: new Date(0).toISOString() })
    .where(eq(lineWork.id, expired));
  await bot("work/done", { run: expired });
  await refuse(
    "work/send",
    { ...pick, replyTo: expired, ref: "48" },
    "not_yours",
  );
  const fifth = await open("47");
  await bot("unlink", { chat: peer });
  await refuse("work/send", fifth, "not_linked");
  await connect(member, peer);
  await refuse("work/send", fifth, "not_yours");
  expect((await runs()).find((r) => r.id === run)).toBeUndefined();
  expect(agent.of("work").some((r) => r.replyTo)).toBe(false);
});

it("shows numbered text only to an older bot and offers no new cards without both ends", async () => {
  const { ask, run, link } = await askGroup();
  expect((await ask(card)).status).toBe(200);
  const old = await botStream();
  await old.until(() => old.of("workAnswer").length === 1);
  expect(old.of("workAnswer")[0].parts).toEqual([{ text: "Which day?" }]);
  await bot("work/done", { run });
  await refuse("work/send", { ...turn(link), replyTo: run }, "input");
  const next = (await bot("work/send", turn(link, "43"))).data.run;
  expect((await ask(card, next)).error.reason).toBe("input");
  expect((await answer(next)).status).toBe(200);
});

it("allows group-only files and keeps the original run after a bot restages the album", async () => {
  const { agent, input, run, link } = await fileGroup();
  const stream = await botStream("?events=1&work=1&workFiles=1");
  await stream.until(() => stream.of("groups").length > 0);
  expect(stream.of("ready")[0].files).toBeUndefined();
  expect(stream.of("ready")[0].workFiles).toBe(1);
  const album = async (id: string, bytes: string) => {
    const staged = await upload(credential, { ...input, run: id }, bytes);
    expect(staged.ok).toBe(true);
    const body = {
      ...turn(link),
      run: id,
      items: [attachment(staged.data.id)],
    };
    expect((await bot("work/send", body)).data).toEqual({ run, online: true });
    return staged.data.id;
  };
  const first = await album(run, "first");
  const other = await album(crypto.randomUUID(), "second");
  await agent.until(() => agent.of("work").length === 1);
  expect(agent.of("work")[0].files[0].id).toBe(first);
  expect(await runs()).toHaveLength(1);
  expect((await request(token, "agent/files/get", { run, id: other })).ok).toBe(
    false,
  );
  expect(
    await (await request(token, "agent/files/get", { run, id: first })).text(),
  ).toBe("first");
  expect(await database.db.$count(lineFile)).toBe(2);
  await deleteActorLineFiles(database.db, member.id);
  expect(await database.db.$count(lineFile)).toBe(0);
});

it("shows no run of another agent, no answered run, and ends a silent one", async () => {
  const { agent, stream, link, run } = await liveGroup();
  await callOp(ctx(member), "agent.create", { handle: "other" });
  const { token: other } = await callOp(ctx(member), "token.create", {
    name: "Test",
    actor: "other",
  });
  const foreign = await liveAgent(other);
  const group = await bot("work/link", {
    chat: peer,
    group: "-33",
    title: "Group",
    agent: "other",
  });
  expect(group.status).toBe(200);
  // Its own group is linked, but this run belongs to the first agent.
  expect((await progress(working(run), other)).data).toEqual({ sent: true });
  await stream.until(() => stream.of("workState").length === 1);
  expect(stream.of("workState")[0].runs).toEqual([]);
  const timers = vi.spyOn(globalThis, "setTimeout");
  await progress(working(run));
  await stream.until(() => stream.of("workState").length === 2);
  expect(stream.of("workState")[1].runs).toHaveLength(1);
  const silent = timers.mock.calls.find(([, ms]) => ms === 45_000)?.[0];
  timers.mockRestore();
  silent?.();
  await stream.until(() => stream.of("workState").length === 3);
  expect(stream.of("workState")[2].runs).toEqual([]);
  await answer(run);
  await progress(working(run, 2));
  await stream.until(() => stream.of("workState").length === 4);
  expect(stream.of("workState")[3].runs).toEqual([]);
  await foreign.close();
  await agent.close();
  expect(link).toBeTruthy();
});

it("leaves out words of a person who is switched off before delivery", async () => {
  const { agent, link, run } = await liveGroup();
  await answer(run);
  await agent.close();
  const context = [
    { chat: peer, text: "switched off" },
    { chat: home, text: "still here" },
  ];
  await bot("work/send", { ...turn(link, "43"), chat: home, context });
  await database.db
    .update(schema.actor)
    .set({ disabledAt: new Date().toISOString() })
    .where(eq(schema.actor.id, member.id));
  const next = await liveAgent();
  await next.until(() => next.of("work").length === 1);
  expect(next.of("work")[0].context).toEqual([
    { from: owner.name, text: "still here" },
  ]);
});

const jobFlags = "events=1&work=1&workJobs=1";
const jobBot = () => botStream(`?${jobFlags}`);
const jobAgent = (who = token) =>
  agentStream(who, `&${jobFlags}&workEvents=1&workQuestions=1`);
const job = (link: string, key = "m.42") => ({
  kind: "job",
  chat: home,
  link,
  agent: "desk",
  key,
  prompt: "ownerMarker Bearer abcdefghijkl",
  text: "privateMarker Bearer abcdefghijkl",
});

it("routes jobs only over opted-in work streams, with a private owner and no fake sender", async () => {
  const { linkId } = await connect(owner, home);
  const agent = await jobAgent();
  const stream = await jobBot();
  await stream.until(() => stream.of("groups").length > 0);
  for (const side of [agent, stream])
    expect(side.of("ready")[0].workJobs).toBe(1);
  const link = await setupGroup();
  for (const target of [linkId, link]) {
    const { data } = await bot("work/send", { ...job(target), thread: "5" });
    expect(data).toEqual({
      run: expect.any(String),
      online: true,
      duplicate: false,
    });
    const { run } = data;
    await agent.until(() => agent.of("work").some((row) => row.run === run));
    expect(agent.of("work").at(-1)).toEqual({
      kind: "job",
      run,
      link: target,
      target: target === link ? "group" : "private",
      prompt: "ownerMarker [redacted]",
      text: "privateMarker [redacted]",
      expiresAt: expect.any(String),
    });
    expect(
      (
        await post(token, "agent/work/answer", {
          run,
          parts: [{ text: "no", question: card }],
        })
      ).error.reason,
    ).toBe("input");
    expect(
      (
        await post(token, "agent/work/answer", {
          run,
          parts: [{ text: "no", files: [crypto.randomUUID()] }],
        })
      ).error.reason,
    ).toBe("input");
    expect((await bot("work/stop", { chat: home, run })).data.sent).toBe(false);
    await post(token, "agent/work/event", {
      instance: "group-test",
      kind: "state",
      seq: 1,
      runs: [{ run, startedAt: new Date().toISOString() }],
    });
    expect((await answer(run, "result Bearer abcdefghijkl")).data).toEqual({
      accepted: true,
    });
    await stream.until(() =>
      stream.of("workAnswer").some((row) => row.run === run),
    );
    expect(stream.of("workAnswer").at(-1)).toEqual({
      kind: "job",
      run,
      link: target,
      group: target === link ? "-11" : null,
      thread: "5",
      chat: home,
      ref: null,
      key: "m.42",
      parts: [{ text: "result [redacted]", format: "md" }],
    });
    expect((await bot("work/done", { run })).data).toEqual({ done: true });
  }
  expect(stream.of("workState").flatMap((row) => row.runs)).toEqual([]);
  expect(await runs()).toMatchObject(
    [0, 1].map(() => ({
      fromLinkId: null,
      ref: null,
      input: null,
      answer: null,
      doneAt: expect.any(String),
    })),
  );
  expect((await bot("work/send", { ...turn(link), chat: home })).status).toBe(
    200,
  );
  expect(stream.state.raw).not.toMatch(
    /ownerMarker|privateMarker|abcdefghijkl/,
  );
  for (const side of [agent, stream]) expect(side.of("message")).toEqual([]);
});

const schedule = (link: string, key = "scheduled") => ({
  ...job(link, key),
  text: undefined,
});
const checkSchedule = (run: string, link: string, who = token) =>
  post(who, "agent/work/schedule", { run, link });

it("replays unread private messages and mentions ahead of queued schedules", async () => {
  const { linkId } = await connect(owner, home);
  await jobBot();
  const live = await jobAgent();
  const link = await setupGroup();
  await live.close();
  const { run } = (await bot("work/send", schedule(linkId))).data;
  const mention = (await bot("work/send", { ...turn(link), chat: home })).data;
  const dm = await bot("send", { chat: home, ref: "99", text: "interactive" });
  expect(dm.status).toBe(200);
  const agent = await jobAgent();
  await agent.until(
    () => agent.of("work").length === 2 && agent.of("message").length === 1,
  );
  expect(
    agent.frames
      .filter((f) => f.event === "message" || f.event === "work")
      .map((f) => f.data.run ?? f.data.id),
  ).toEqual([dm.data.id, mention.run, run]);
});

it("rechecks a private schedule before launch and never approves a group or webhook", async () => {
  const { linkId } = await connect(owner, home);
  const agent = await jobAgent();
  await jobBot();
  const group = await setupGroup();
  const prompt = "😀".repeat(1000);
  const { run } = (await bot("work/send", { ...schedule(linkId), prompt }))
    .data;
  const other = (await bot("work/send", schedule(group))).data;
  const hook = (await bot("work/send", job(linkId))).data;
  await agent.until(() => agent.of("work").length === 3);
  const frame = agent.of("work").find((row) => row.run === run);
  expect(frame).toEqual({
    kind: "job",
    run,
    link: linkId,
    target: "private",
    prompt,
    expiresAt: expect.any(String),
  });
  expect((await checkSchedule(run, linkId)).data).toEqual({ prompt });
  for (const [id, link] of [
    [run, group],
    [other.run, group],
    [hook.run, linkId],
  ])
    expect((await checkSchedule(id, link)).error.reason).toBe("unknown");
  expect((await bot("work/send", schedule(linkId, "m.42"))).data).toMatchObject(
    { run: hook.run, duplicate: true },
  );
  expect((await checkSchedule(hook.run, linkId)).error.reason).toBe("unknown");
  await answer(run);
  expect((await checkSchedule(run, linkId)).error.reason).toBe("unknown");
  const pending = (await bot("work/send", schedule(linkId, "next"))).data;
  await bot("unlink", { chat: home });
  expect((await checkSchedule(pending.run, linkId)).error.reason).toBe(
    "unknown",
  );
});

it("never replays old or damaged job bodies as schedules", async () => {
  const { linkId } = await connect(owner, home);
  await jobBot();
  const invalid = [
    { text: "old data" },
    { prompt: "no source" },
    { source: "webhook" as const, prompt: "lost data" },
    { source: "schedule" as const, prompt: "mixed", text: "webhook" },
  ];
  const ids = [];
  for (const [index, input] of invalid.entries()) {
    const { run } = (await bot("work/send", job(linkId, String(index)))).data;
    ids.push(run);
    await database.db
      .update(lineWork)
      .set({ input })
      .where(eq(lineWork.id, run));
  }
  const last = (await bot("work/send", job(linkId))).data;
  const agent = await jobAgent();
  await agent.until(() => agent.of("work").some((row) => row.run === last.run));
  expect(agent.of("work").map((row) => row.run)).toEqual([last.run]);
  for (const run of ids)
    expect((await checkSchedule(run, linkId)).error.reason).toBe("unknown");
});

it("refuses foreign job routes, pin changes and attempts to add capabilities", async () => {
  const { linkId } = await connect(owner, home);
  const other = await connect(member, peer);
  await callOp(ctx(member), "agent.create", { handle: "foreign" });
  await callOp(ctx(owner), "agent.create", { handle: "second" });
  const second = (
    await callOp(ctx(owner), "token.create", {
      name: "Second",
      actor: "second",
    })
  ).token;
  const agent = await jobAgent();
  await jobAgent(second);
  const stream = await jobBot();
  const link = await setupGroup();
  for (const patch of [
    { link: other.linkId },
    { agent: "foreign" },
    { link, agent: "second" },
    { chat: peer, link, agent: "foreign" },
    { chat: peer, agent: "foreign" },
  ])
    await refuse("work/send", { ...schedule(linkId), ...patch }, "not_yours");
  for (const patch of [
    { key: "" },
    { key: "x\n" },
    { key: "ą" },
    { key: "x".repeat(129) },
    { prompt: undefined },
    { prompt: "" },
    { prompt: null },
    { prompt: "😀".repeat(1001) },
    { prompt: "\0" },
    { prompt: "\ud800" },
    { source: "schedule" },
    { target: "private" },
    { text: null },
    { text: "\ud800" },
    { text: "" },
    { text: "a".repeat(4001) },
    { text: "\0" },
    { thread: "0" },
    { ref: "1" },
    { from: "owner" },
    { context: [] },
    { run: crypto.randomUUID() },
    { tools: ["Bash"] },
    { folder: "." },
    { instruction: "privateMarker" },
  ])
    await refuse("work/send", { ...job(linkId), ...patch }, "input");
  expect(await runs()).toHaveLength(0);
  const { run } = (await bot("work/send", schedule(linkId))).data;
  await agent.until(() => agent.of("work").length === 1);
  expect((await checkSchedule(run, linkId, second)).error.reason).toBe(
    "unknown",
  );
  expect((await answer(run, "hidden", second)).error.reason).toBe("unknown");
  expect(
    (await bot("settings", { chat: home, set: { agent: "second" } })).status,
  ).toBe(200);
  await refuse("work/send", schedule(linkId), "not_yours");
  expect((await checkSchedule(run, linkId)).error.reason).toBe("unknown");
  expect((await answer(run)).error.reason).toBe("unknown");
  const group = (await bot("work/send", job(link))).data;
  await agent.until(() => agent.of("work").length === 2);
  await bot("work/unlink", { link });
  expect((await answer(group.run)).error.reason).toBe("unknown");
  expect(stream.of("workAnswer")).toEqual([]);
});

it("keeps jobs pending through older peers and rechecks the target before replay", async () => {
  const { linkId } = await connect(owner, home);
  const oldBot = await botStream();
  const oldAgent = await agentStream();
  for (const side of [oldAgent, oldBot])
    expect(side.of("ready")[0].workJobs).toBeUndefined();
  await refuse("work/send", job(linkId), "unknown");
  const stream = await jobBot();
  const { run, online } = (await bot("work/send", job(linkId))).data;
  expect(online).toBe(false);
  expect((await answer(run)).error.reason).toBe("unknown");
  await stream.close();
  await oldAgent.close();
  expect(oldAgent.of("work")).toEqual([]);
  const legacy = await botStream();
  const agent = await jobAgent();
  await agent.until(() => agent.of("workLinks").length > 0);
  expect(agent.of("work")).toEqual([]);
  const current = await jobBot();
  await agent.until(() => agent.of("work").length === 1);
  await current.close();
  const older = await botStream();
  expect((await answer(run)).data).toEqual({ accepted: true });
  await older.close();
  for (const side of [legacy, older]) expect(side.of("workAnswer")).toEqual([]);
  const resumed = await jobBot();
  await resumed.until(() => resumed.of("workAnswer").length === 1);
  expect(resumed.of("workAnswer")[0].run).toBe(run);
  await resumed.close();
  await connect(owner, home);
  const next = await jobBot();
  await next.until(() => next.of("groups").length > 0);
  expect(next.of("workAnswer")).toEqual([]);
  expect(await runs()).toEqual([]);
});

it("keeps a job key for 48 hours through concurrent retries, restarts and lost receipts", async () => {
  const { linkId } = await connect(owner, home);
  const stream = await jobBot();
  const input = {
    ...job(linkId, `${" ".repeat(127)}~`),
    text: "a".repeat(4000),
  };
  const submit = () => bot("work/send", input);
  const pair = await Promise.all([submit(), submit()]);
  expect(pair.map((row) => row.data.duplicate).sort()).toEqual([false, true]);
  const run = pair[0].data.run;
  expect(pair[1].data.run).toBe(run);
  await stream.close();
  lineOpen.returned.clear();
  lineOpen.fileClosed.clear();
  const again = await jobBot();
  const live = await jobAgent();
  await live.until(() => live.of("work").length === 1);
  const replay = await bot("work/send", { ...input, text: "replacement" });
  expect(replay.data).toEqual({ run, online: true, duplicate: true });
  await refuse("work/send", { ...input, thread: "1" }, "not_yours");
  expect(live.of("work")[0].text).toBe(input.text);
  await live.close();
  const resumed = await jobAgent();
  await resumed.until(() => resumed.of("work").length === 1);
  expect(resumed.of("work")[0].run).toBe(run);
  await again.close();
  expect((await answer(run, "first")).status).toBe(200);
  expect((await answer(run, "late")).status).toBe(200);
  const delivery = await jobBot();
  await delivery.until(() => delivery.of("workAnswer").length === 1);
  expect(delivery.of("workAnswer")[0].parts[0].text).toBe("first");
  await delivery.close();
  expect((await bot("work/done", { run })).data).toEqual({ done: true });
  const final = await jobBot();
  await final.until(() => final.of("groups").length === 1);
  expect((await submit()).data).toEqual({ run, online: true, duplicate: true });
  expect(final.of("workAnswer")).toEqual([]);
  const [receipt] = await runs();
  expect(receipt).toMatchObject({ input: null, answer: null });
  expect(Date.parse(receipt.expiresAt) - Date.parse(receipt.createdAt)).toBe(
    48 * 3600000,
  );
  await database.db.update(lineWork).set({
    createdAt: sql`clock_timestamp()-interval '49 hours'`,
    expiresAt: sql`clock_timestamp()-interval '1 hour'`,
  });
  const fresh = await submit();
  expect(fresh.data.run).not.toBe(run);
  expect(fresh.data.duplicate).toBe(false);
  expect(await runs()).toHaveLength(1);
});

it("erases expired jobs without reopening their keys or delivering stale answers", async () => {
  const { linkId } = await connect(owner, home);
  const stream = await jobBot();
  const live = await jobAgent();
  const first = job(linkId, "one"),
    second = job(linkId, "two");
  const sent = await bot("work/send", first);
  const waiting = await bot("work/send", second);
  await live.until(() => live.of("work").length === 2);
  await stream.close();
  await answer(sent.data.run);
  await database.db.update(lineWork).set({
    createdAt: sql`clock_timestamp()-interval '25 hours'`,
    expiresAt: sql`clock_timestamp()-interval '1 hour'`,
  });
  expect((await answer(waiting.data.run)).error.reason).toBe("unknown");
  await live.close();
  const botAgain = await jobBot();
  const agentAgain = await jobAgent();
  await agentAgain.until(() => agentAgain.of("workLinks").length > 0);
  for (const request of [first, second])
    expect((await bot("work/send", request)).data.duplicate).toBe(true);
  expect(botAgain.of("workAnswer")).toEqual([]);
  expect(agentAgain.of("work")).toEqual([]);
  for (const row of await runs()) {
    expect(row).toMatchObject({
      input: null,
      answer: null,
      doneAt: expect.any(String),
    });
    expect(Date.parse(row.expiresAt) - Date.parse(row.createdAt)).toBe(
      48 * 3600000,
    );
  }
});

it("bounds 200 jobs across group and private links without taking another owner's or a group's allowance", async () => {
  const { linkId } = await connect(owner, home);
  const other = await connect(member, peer);
  await callOp(ctx(member), "agent.create", { handle: "another" });
  await jobBot();
  standIn();
  const link = await setupGroup();
  for (let i = 0; i < 200; i++) {
    const response = await bot(
      "work/send",
      job(i % 2 ? link : linkId, `source.${i}`),
    );
    if (i < 20)
      expect(response.data).toMatchObject({ online: false, duplicate: false });
    else expect(response.error).toMatchObject({ reason: "slow_down" });
  }
  expect(await runs()).toHaveLength(20);
  expect((await bot("work/send", job(linkId, "source.0"))).data.duplicate).toBe(
    true,
  );
  expect(
    (
      await bot("work/send", {
        ...job(other.linkId),
        chat: peer,
        agent: "another",
      })
    ).status,
  ).toBe(200);
  expect((await bot("work/send", turn(link))).status).toBe(200);
  const [first] = await runs();
  await bot("work/done", { run: first.id });
  expect((await bot("work/send", job(linkId, "new"))).status).toBe(200);
});

it("withdraws a pending job on done and ignores a late answer", async () => {
  const { linkId } = await connect(owner, home);
  const stream = await jobBot();
  const agent = await jobAgent();
  const { run } = (await bot("work/send", job(linkId))).data;
  await agent.until(() => agent.of("work").length === 1);
  await bot("work/done", { run });
  await agent.until(() => agent.of("workStop").length === 1);
  expect(agent.of("workStop")).toEqual([{ run }]);
  expect((await answer(run)).data).toEqual({ accepted: true });
  expect((await bot("work/send", job(linkId))).data.duplicate).toBe(true);
  expect(await runs()).toMatchObject([
    { doneAt: expect.any(String), input: null, answer: null },
  ]);
  expect(stream.of("workAnswer")).toEqual([]);
});

it("accepts a job only when chat, link and agent belong to one person", async () => {
  const { linkId } = await connect(owner, home);
  const other = await connect(member, peer);
  await callOp(ctx(member), "agent.create", { handle: "foreign" });
  await jobBot();
  await jobAgent();
  const group = await setupGroup();
  for (const from of [home, peer])
    for (const link of [linkId, group, other.linkId])
      for (const agent of ["desk", "foreign"]) {
        const input = { ...schedule(link), chat: from, agent };
        const mine = from === home && link !== other.linkId && agent === "desk";
        const theirs =
          from === peer && link === other.linkId && agent === "foreign";
        if (mine || theirs)
          expect((await bot("work/send", input)).status).toBe(200);
        else await refuse("work/send", input, "not_yours");
      }
});

it("starts and delivers nothing after the agent moved to another person", async () => {
  const { linkId } = await connect(owner, home);
  await connect(member, peer);
  const stream = await jobBot();
  const agent = await jobAgent();
  const queued = (await bot("work/send", schedule(linkId, "queued"))).data;
  const answered = (await bot("work/send", schedule(linkId, "answered"))).data;
  await agent.until(() => agent.of("work").length === 2);
  await stream.close();
  expect((await answer(answered.run)).status).toBe(200);
  await database.db
    .update(schema.actor)
    .set({ ownerId: member.id })
    .where(eq(schema.actor.id, agentId));
  expect((await checkSchedule(queued.run, linkId)).status).not.toBe(200);
  expect((await answer(queued.run)).status).not.toBe(200);
  await agent.close();
  const later = await jobBot();
  const next = await jobAgent();
  await next.until(() => next.of("workLinks").length > 0);
  await later.until(() => later.of("groups").length > 0);
  // A replayed answer would arrive before the receipt of this request.
  await bot("work/done", { run: crypto.randomUUID() });
  expect(next.of("work")).toEqual([]);
  expect(later.of("workAnswer")).toEqual([]);
});

it("sends no waiting job to a listener that did not ask for jobs", async () => {
  const { linkId } = await connect(owner, home);
  await jobBot();
  const { run } = (await bot("work/send", schedule(linkId))).data;
  const older = await agentStream(token, "&events=1&work=1&workEvents=1");
  await older.until(() => older.of("workLinks").length > 0);
  const link = await setupGroup();
  await connect(member, peer);
  await bot("work/send", turn(link));
  await older.until(() => older.of("work").length > 0);
  expect(older.of("work").map((row) => row.kind)).not.toContain("job");
  expect((await checkSchedule(run, linkId)).error.reason).toBe("unknown");
});

it("takes the new bytes of a part when a turn ran again before its answer", async () => {
  const { link, meta } = await fileGroup();
  const run = (await bot("work/send", turn(link))).data.run;
  const out = { ...meta, run, part: "1" };
  const first = await upload(token, out, "first");
  expect(await upload(token, out, "first")).toEqual(first);
  const second = await upload(token, out, "second");
  expect(second.ok).toBe(true);
  expect(
    (await post(token, "agent/work/answer", fileParts(run, [second.data.id])))
      .data.accepted,
  ).toBe(true);
  expect((await upload(token, out, "third")).error.reason).toBe("unknown");
  const read = await request(credential, "files/get", {
    chat: peer,
    id: second.data.id,
    run,
  });
  expect(await read.text()).toBe("second");
  expect(await database.db.$count(lineFile)).toBe(1);
});

it("refuses a run ID, a late part and a switched off server for group files", async () => {
  const { input, link, run, meta, agent } = await fileGroup();
  const staged = await upload(credential, input);
  const refused = async (who: string, fields: object) => {
    const result = await upload(who, fields);
    return result.error?.reason;
  };
  for (const change of [
    { chat: home },
    { thread: "6" },
    { ref: "43" },
    { link: await setupGroup("-22") },
  ])
    expect(await refused(credential, { ...input, part: "43", ...change })).toBe(
      "unknown",
    );
  const caption = "Bearer abcdefghijkl";
  const items = [{ ...attachment(staged.data.id), caption }];
  await bot("work/send", { ...turn(link), run, items });
  await agent.until(() => agent.of("work").length > 0);
  expect(agent.of("work")[0].files[0].caption).toBe("[redacted]");
  expect(await refused(credential, { ...input, part: "43" })).toBe("unknown");
  const get = () =>
    request(token, "agent/files/get", { run, id: staged.data.id });
  vi.stubEnv("ZACK_LINE_FILES", "off");
  expect(await refused(token, { ...meta, part: "1" })).toBe("files_off");
  expect((await get()).ok).toBe(false);
  vi.stubEnv("ZACK_LINE_FILES", undefined);
  expect((await get()).ok).toBe(true);
  expect((await upload(token, { ...meta, part: "1" })).ok).toBe(true);
  expect((await answer(run)).status).toBe(200);
  expect(await refused(token, { ...meta, part: "2" })).toBe("unknown");
  expect(await database.db.$count(lineFile)).toBe(2);
});

it("refuses a card number that another question already used", async () => {
  const { link, pick, ask } = await askGroup();
  expect((await ask(card)).data.accepted).toBe(true);
  expect((await bot("work/send", pick)).status).toBe(200);
  const next = (await bot("work/send", turn(link, "43"))).data.run;
  expect((await ask(card, next)).data.accepted).toBe(true);
  await refuse("work/send", { ...pick, replyTo: next }, "not_yours");
});

it("closes only a card belonging to the stopped run's requester", async () => {
  const { link, agent, stream, run, pick, ask } = await askGroup(
    `${questionFlags}&workStopCard=1`,
  );
  for (const side of [agent, stream])
    expect(side.of("ready")[0].workStopCard).toBe(1);
  expect((await ask(card)).data.accepted).toBe(true);
  await bot("work/done", { run });
  const other = (await bot("work/send", { ...turn(link, "43"), chat: home }))
    .data.run;
  expect((await stopRun(other, home)).data).toEqual({
    sent: true,
    question: null,
  });
  const next = (await bot("work/send", pick)).data.run;
  expect((await ask(card, next)).data.accepted).toBe(true);
  await bot("work/done", { run: next });
  const own = (await bot("work/send", turn(link, "44"))).data.run;
  expect((await stopRun(own)).data).toEqual({ sent: true, question: next });
  await agent.until(() => agent.of("workStop").length === 2);
  expect(agent.of("workStop")).toEqual([
    { run: other, question: null },
    { run: own, question: next },
  ]);
  await refuse("work/send", { ...pick, ref: "45", replyTo: next }, "not_yours");
});

it.each([
  ["bot", `${questionFlags}&workStopCard=1`, questionFlags],
  ["listener", questionFlags, `${questionFlags}&workStopCard=1`],
])("stops as before with an older %s", async (_, flags, botFlags) => {
  const { link, agent, run, ask } = await askGroup(flags, botFlags);
  expect((await ask(card)).data.accepted).toBe(true);
  await bot("work/done", { run });
  const next = (await bot("work/send", turn(link, "43"))).data.run;
  expect((await stopRun(next)).data).toEqual({ sent: true });
  await agent.until(() => agent.of("workStop").length === 1);
  expect(agent.of("workStop")).toEqual([{ run: next }]);
});

const draftFlags = "events=1&work=1&workDrafts=1";
const draftBot = () => botStream(`?${draftFlags}`);
const draftAgent = (who = token) => agentStream(who, `&${draftFlags}`);

it("negotiates drafts separately on each work stream", async () => {
  for (const flags of [
    "events=1&work=1&workJobs=1",
    "events=1&workDrafts=1",
    "work=1&workDrafts=1",
    draftFlags,
  ]) {
    const bot = await botStream(`?${flags}`);
    const agent = await agentStream(token, `&${flags}`);
    for (const stream of [bot, agent]) {
      expect(stream.of("ready")[0].workDrafts).toBe(
        flags === draftFlags ? 1 : undefined,
      );
      await stream.close();
    }
  }
  vi.stubEnv("ZACK_LINE_WORK", "off");
  for (const side of [await draftBot(), await draftAgent()])
    expect(side.of("ready")[0].workDrafts).toBeUndefined();
});

const draft = (link: string) => ({
  kind: "draft",
  chat: home,
  link,
  agent: "desk",
  key: crypto.randomUUID(),
  prompt: "fixedMarker",
  text: "privateMarker Bearer abcdefghijkl",
  instruction: "ownerMarker",
});
const replyDraft = (
  run: string,
  key: string,
  more: object = { text: "resultMarker" },
  who = token,
) => post(who, "agent/work/answer", { kind: "draft", run, key, ...more });

it("delivers a draft once to its own stream, without a row or an ordinary message", async () => {
  const { linkId } = await connect(owner, home);
  const agent = await draftAgent();
  const stream = await draftBot();
  const request = draft(linkId);
  const events: unknown[] = [];
  bus.subscribe((event) => events.push(event));
  const { data } = await bot("work/send", request);
  expect(data).toEqual({ run: expect.any(String), online: true });
  const { run } = data;
  const { key } = request;
  await agent.until(() => agent.of("work").length === 1);
  expect(agent.of("work")).toEqual([
    {
      kind: "draft",
      link: linkId,
      run,
      key,
      prompt: request.prompt,
      text: "privateMarker [redacted]",
      instruction: request.instruction,
    },
  ]);
  expect(await runs()).toEqual([]);
  expect((await answer(run)).error.reason).toBe("unknown");
  expect((await replyDraft(crypto.randomUUID(), key)).error.reason).toBe(
    "unknown",
  );
  expect((await replyDraft(run, crypto.randomUUID())).error.reason).toBe(
    "unknown",
  );
  const replies = await Promise.all([
    replyDraft(run, key),
    replyDraft(run, key),
  ]);
  expect(replies.map((r) => r.status).sort()).toEqual([200, 404]);
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")).toEqual([
    {
      kind: "draft",
      run,
      key,
      link: linkId,
      agent: "desk",
      chat: home,
      text: "resultMarker",
    },
  ]);
  expect((await replyDraft(run, key)).error.reason).toBe("unknown");
  expect((await bot("work/done", { run })).data).toEqual({ done: true });
  expect(await runs()).toEqual([]);
  expect(await database.db.select().from(schema.relayMessage)).toEqual([]);
  expect(JSON.stringify(events)).not.toContain("Marker");
  expect(agent.of("message")).toEqual([]);
  expect(stream.of("message")).toEqual([]);
  expect(stream.of("workAnswer")).toHaveLength(1);
});

it("cancels a draft on replacement, withdrawal, agent change and unlink", async () => {
  const { linkId } = await connect(owner, home);
  const agent = await draftAgent();
  const stream = await draftBot();
  const send = async () => {
    const request = draft(linkId);
    const { data } = await bot("work/send", request);
    return { run: data.run, key: request.key };
  };
  const first = await send();
  const second = await send();
  await bot("work/done", { run: second.run });
  const third = await send();
  await callOp(ctx(owner), "agent.create", { handle: "other" });
  const other = (
    await callOp(ctx(owner), "token.create", { name: "Other", actor: "other" })
  ).token;
  await draftAgent(other);
  expect(
    (await replyDraft(third.run, third.key, undefined, other)).error.reason,
  ).toBe("unknown");
  await callOp(ctx(owner), "line.update", { agent: "other" });
  await agent.until(() => agent.of("workStop").length === 3);
  await refuse("work/send", draft(linkId), "not_yours");
  await bot("settings", { chat: home, set: { agent: "desk" } });
  const last = await send();
  await bot("unlink", { chat: home });
  await agent.until(() => agent.of("workStop").length === 4);
  const turns = [first, second, third, last];
  expect(agent.of("workStop")).toEqual(turns.map(({ run }) => ({ run })));
  for (const { run, key } of turns)
    expect((await replyDraft(run, key)).error.reason).toBe("unknown");
  expect(stream.of("workAnswer").map((r) => r.reason)).toEqual([
    "replaced",
    "changed",
    "changed",
  ]);
  expect(await runs()).toEqual([]);
});

it("refuses a draft at once without a live pair that supports it", async () => {
  const { linkId } = await connect(owner, home);
  const request = draft(linkId);
  await refuse("work/send", request, "drafts_off");
  const oldBot = await botStream();
  await refuse("work/send", request, "drafts_off");
  await oldBot.close();
  const stream = await draftBot();
  await refuse("work/send", request, "no_agent");
  // An older listener, Codex and other programs do not ask for drafts.
  const old = await agentStream();
  await refuse("work/send", request, "drafts_off");
  await old.close();
  const agent = await draftAgent();
  await agent.close();
  await refuse("work/send", request, "no_agent");
  await draftAgent();
  vi.stubEnv("ZACK_LINE_WORK", "off");
  await refuse("work/send", request, "drafts_off");
  expect([
    ...old.of("work"),
    ...old.of("message"),
    ...agent.of("work"),
  ]).toEqual([]);
  expect(stream.of("workAnswer")).toEqual([]);
  expect(await runs()).toEqual([]);
  expect(await database.db.select().from(schema.relayMessage)).toEqual([]);
});

it("takes three bounded fields and only the person's own link and agent", async () => {
  const { linkId } = await connect(owner, home);
  const other = await connect(member, peer);
  const agent = await draftAgent();
  await draftBot();
  const request = draft(linkId);
  const { text: _, ...noText } = request;
  const { prompt: __, ...noPrompt } = request;
  for (const body of [
    noText,
    noPrompt,
    { ...request, text: "" },
    { ...request, text: "a".repeat(12_001) },
    { ...request, text: "\ud800" },
    { ...request, prompt: "a".repeat(2001) },
    { ...request, instruction: "" },
    { ...request, instruction: "a".repeat(2001) },
    { ...request, thread: "5" },
    { ...request, ref: "42" },
    { ...request, key: "short" },
    // Grows past the limit once the secret is hidden.
    { ...request, text: "x://a:b@ ".repeat(1300) },
  ])
    await refuse("work/send", body, "input");
  const group = await setupGroup();
  await refuse("work/send", { ...request, link: group }, "not_yours");
  await refuse("work/send", { ...request, link: other.linkId }, "not_yours");
  await refuse("work/send", { ...request, agent: "other" }, "not_yours");
  await refuse("work/send", { ...request, chat: peer }, "no_agent");
  await refuse(
    "work/send",
    { ...request, chat: { kind: "private", id: "999" } },
    "not_linked",
  );
  expect(agent.of("work")).toEqual([]);
  // The limits themselves, in the longest form a JSON body can have.
  const longest = "\u20ac";
  const { data } = await bot("work/send", {
    ...request,
    agent: "@Desk",
    prompt: longest.repeat(2000),
    text: longest.repeat(12_000),
    instruction: longest.repeat(2000),
  });
  await agent.until(() => agent.of("work").length === 1);
  expect(agent.of("work")[0].text).toHaveLength(12_000);
  await refuse("work/send", request, "input");
  for (const more of [
    { text: "a".repeat(4001) },
    { text: "" },
    { reason: "resultMarker" },
    { text: "a", reason: "failed" },
    {},
  ])
    expect((await replyDraft(data.run, request.key, more)).error.reason).toBe(
      "input",
    );
  expect(
    (await replyDraft(data.run, request.key, { text: longest.repeat(4000) }))
      .status,
  ).toBe(200);
});

it("keeps the drafts of two people apart and tells why there is none", async () => {
  await callOp(ctx(member), "agent.create", { handle: "second" });
  const second = (
    await callOp(ctx(member), "token.create", {
      name: "Second",
      actor: "second",
    })
  ).token;
  const { linkId } = await connect(owner, home);
  const { linkId: peerLink } = await connect(member, peer);
  const mine = await draftAgent();
  const theirs = await draftAgent(second);
  const stream = await draftBot();
  const a = draft(linkId);
  const b = { ...draft(peerLink), chat: peer, agent: "second" };
  const { data: one } = await bot("work/send", a);
  const { data: two } = await bot("work/send", b);
  expect(
    (await replyDraft(one.run, a.key, undefined, second)).error.reason,
  ).toBe("unknown");
  await bot("unlink", { chat: peer });
  await theirs.until(() => theirs.of("workStop").length === 1);
  expect(theirs.of("workStop")).toEqual([{ run: two.run }]);
  expect(mine.of("workStop")).toEqual([]);
  expect((await replyDraft(one.run, a.key, { reason: "unsafe" })).status).toBe(
    200,
  );
  await stream.until(() => stream.of("workAnswer").length === 2);
  expect(stream.of("workAnswer")).toEqual([
    expect.objectContaining({ run: two.run, chat: peer, reason: "changed" }),
    {
      kind: "draft",
      run: one.run,
      key: a.key,
      link: linkId,
      agent: "desk",
      chat: home,
      reason: "unsafe",
      message: expect.stringContaining("not trusted with this chat"),
    },
  ]);
});

it("ends a draft with its listener, its bot and after two minutes, without a replay", async () => {
  const { linkId } = await connect(owner, home);
  const said = [
    vi.spyOn(console, "log"),
    vi.spyOn(console, "error"),
    vi.spyOn(console, "warn"),
  ];
  let agent = await draftAgent();
  let stream = await draftBot();
  const send = async () => {
    const request = draft(linkId);
    const { data } = await bot("work/send", request);
    return [data.run, request.key] as const;
  };
  const first = await send();
  await agent.close();
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0]).toMatchObject({
    run: first[0],
    reason: "offline",
  });
  agent = await draftAgent();
  expect((await replyDraft(...first)).error.reason).toBe("unknown");

  const second = await send();
  await stream.close();
  await agent.until(() => agent.of("workStop").length === 1);
  stream = await draftBot();
  expect((await replyDraft(...second)).error.reason).toBe("unknown");

  const timers = vi.spyOn(globalThis, "setTimeout");
  const third = await send();
  const [timer] = timers.mock.calls.filter(([, ms]) => ms === 120_000);
  timers.mockRestore();
  (timer[0] as () => void)();
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0]).toMatchObject({
    run: third[0],
    reason: "timeout",
  });
  expect((await replyDraft(...third)).error.reason).toBe("unknown");
  expect(agent.of("workStop")).toEqual([{ run: second[0] }, { run: third[0] }]);

  // Neither side hears of an old draft again.
  await agent.close();
  await stream.close();
  agent = await draftAgent();
  stream = await draftBot();
  const last = await send();
  await agent.until(() => agent.of("work").length === 1);
  expect(agent.of("work")[0].run).toBe(last[0]);
  expect(stream.of("workAnswer")).toEqual([]);
  expect(await runs()).toEqual([]);
  expect(JSON.stringify(said.map((spy) => spy.mock.calls))).not.toContain(
    "Marker",
  );
  for (const spy of said) spy.mockRestore();
});
