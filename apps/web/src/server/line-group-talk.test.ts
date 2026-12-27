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
  lineFile,
  lineWork,
} from "../../../../packages/core/src/db/schema-ours";
import { lineOpen } from "../../../../packages/core/src/line";
import { chat, doorOf, quiet } from "./line-test";

const state = vi.hoisted(() => ({ runtime: undefined as unknown }));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

let database: Awaited<ReturnType<typeof createTestDb>>;
let bus: EventBus;
let people: Actor[];
let credential: string;
let token: string;
const [home, peer, guest] = ["101", "202", "303"].map(chat);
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
};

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
      ["owner", "member", "guest"].map((id) => ({
        id,
        name: id,
        email: `${id}@example.test`,
      })),
    )
    .returning();
  people = [];
  for (const user of users) people.push(await provisionActor(db, user));
  await enableTestAreas(db);
  await callOp(ctx(people[0]), "agent.create", { handle: "desk" });
  token = (
    await callOp(ctx(people[0]), "token.create", {
      name: "Test",
      actor: "desk",
    })
  ).token;
  credential = (await callOp(ctx(people[0]), "line.credential", {})).secret;
  await bot("bot", { username: "example_bot" });
}, 60_000);

afterEach(async () => {
  lineOpen.bot?.close();
  for (const stream of lineOpen.agents.values()) stream.close();
  vi.unstubAllEnvs();
  await database.close();
});

const base = "events=1&work=1&workEvents=1&workQuestions=1&workStopCard=1";
const all = `${base}&files=1&workFiles=1&workAdd=1&workTalk=1`;
const listener = (flags = all) =>
  listen(token, `agent/stream?instance=talk-test&files=1&${flags}`);
const start = async (flags = all, botFlags = all) => {
  for (const [i, to] of [home, peer, guest].entries())
    await connect(people[i], to);
  const agent = await listener(flags);
  const stream = await listen(credential, `stream?${botFlags}`);
  await stream.until(() => stream.of("groups").length > 0);
  const { data } = await bot("work/link", {
    chat: home,
    group: "-11",
    agent: "desk",
    title: "Group title",
  });
  const link = data.link as string;
  let ref = 40;
  const send = (from: typeof home, more: object = {}) => {
    ref += 1;
    return bot("work/send", {
      chat: from,
      link,
      thread: "5",
      ref: String(ref),
      text: `privateMarker ${ref}`,
      ...more,
    });
  };
  return { agent, stream, link, send };
};
const answer = (run: string, more: object = {}) =>
  post(token, "agent/work/answer", {
    run,
    parts: [{ text: "answer" }],
    ...more,
  });
const join = (run: string, to: string, result?: string) =>
  post(token, "agent/work/join", { run, to, ...(result && { result }) });
const rows = () => database.db.select().from(lineWork);
const row = async (run: string) => (await rows()).find((r) => r.id === run);
const card = {
  prompt: "Which day?",
  options: [{ label: "Today" }, { label: "Tomorrow" }],
};

it("joins a further message of another member and settles both with one answer", async () => {
  const { agent, stream, send } = await start();
  for (const side of [agent, stream])
    expect(side.of("ready")[0]).toMatchObject({ workAdd: 1, workTalk: 1 });
  const { run } = (await send(home)).data;
  const add = await send(peer, { add: run });
  expect(add.data).toEqual({
    run: expect.any(String),
    online: true,
    add: "sent",
  });
  await agent.until(() => agent.of("work").length === 2);
  expect(agent.of("work")[0]).toMatchObject({ workAdd: 1, workTalk: 1 });
  expect(agent.of("work")[0]).not.toHaveProperty("add");
  expect(agent.of("work")[1]).toMatchObject({
    run: add.data.run,
    add: run,
    from: "member",
    thread: "5",
  });
  expect((await join(add.data.run, run)).data).toEqual({ join: true });
  expect(stream.of("workAdded")).toEqual([]);
  expect((await join(add.data.run, run, "joined")).data.join).toBe(true);
  await stream.until(() => stream.of("workAdded").length === 1);
  expect(stream.of("workAdded")).toEqual([
    {
      run: add.data.run,
      to: run,
      result: "joined",
      link: expect.any(String),
      group: "-11",
      thread: "5",
      ref: "42",
      chat: peer,
    },
  ]);
  // Until the answer is safe, a restart offers both again.
  await agent.close();
  const again = await listener();
  await again.until(() => again.of("work").length === 2);
  expect(again.of("work").map((r) => r.add)).toEqual([undefined, run]);
  await answer(run, { joined: [add.data.run] });
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0]).toMatchObject({
    run,
    chat: home,
    joined: [{ run: add.data.run, ref: "42" }],
  });
  expect(await row(add.data.run)).toMatchObject({
    input: null,
    answer: null,
    doneAt: expect.any(String),
  });
  // The same message once more is the same receipt.
  expect((await send(peer, { add: run, ref: "42" })).data).toMatchObject({
    run: add.data.run,
    add: "joined",
  });
  expect(stream.state.raw).not.toContain("privateMarker");
});

it("lets a message that came too late go on once as its own request", async () => {
  const { agent, stream, send } = await start();
  const { run } = (await send(home)).data;
  const add = (await send(peer, { add: run })).data.run;
  expect((await join(add, run, "late")).data).toEqual({ join: true });
  await stream.until(() => stream.of("workAdded").length === 1);
  expect(stream.of("workAdded")[0]).toMatchObject({ run: add, result: "late" });
  expect((await join(add, run)).data).toEqual({ join: false });
  // Not even a listener that thinks otherwise can settle it with this answer.
  await answer(run, { joined: [add] });
  expect((await row(add))?.doneAt).toBeNull();
  const after = await send(peer, { add: run });
  expect(after.data.add).toBe("late");
  await agent.until(() => agent.of("work").length === 3);
  expect(agent.of("work")[2]).not.toHaveProperty("add");
  await answer(add);
  await stream.until(() => stream.of("workAnswer").length === 2);
  expect(stream.of("workAnswer")[1]).toMatchObject({ run: add, chat: peer });
  expect(stream.of("workAnswer")[0]).not.toHaveProperty("joined");
});

it("lets nothing join a turn that is answered already", async () => {
  const { agent, send } = await start();
  const { run } = (await send(home)).data;
  const add = (await send(peer, { add: run })).data.run;
  await answer(run);
  expect((await join(add, run)).data).toEqual({ join: false });
  expect((await join(add, run, "joined")).data).toEqual({ join: false });
  expect((await join(add, run, "late")).data).toEqual({ join: true });
  expect((await answer(add)).data).toEqual({ accepted: true });
  expect(agent.of("work")).toHaveLength(2);
});

it("says that joining is off and keeps the message as an ordinary request", async () => {
  const { agent, send } = await start(`${base}&workTalk=1`);
  expect(agent.of("ready")[0].workAdd).toBeUndefined();
  const { run } = (await send(home)).data;
  const add = await send(peer, { add: run });
  expect(add.data.add).toBe("off");
  await agent.until(() => agent.of("work").length === 2);
  expect(agent.of("work")[1]).not.toHaveProperty("add");
  expect((await join(add.data.run, run)).error.reason).toBe("unknown");
});

it("checks both people again at the moment of joining, and the topic at every step", async () => {
  const { send, link } = await start();
  const { run } = (await send(home)).data;
  const other = (await send(guest, { thread: "6" })).data.run;
  expect((await send(peer, { add: other })).data.add).toBe("late");
  const add = (await send(peer, { add: run })).data.run;
  expect((await join(add, other)).data).toEqual({ join: false });
  await bot("unlink", { chat: peer });
  expect((await join(add, run)).error.reason).toBe("unknown");
  expect((await join(add, run, "joined")).error.reason).toBe("unknown");
  const left = (await send(guest, { add: run })).data.run;
  await database.db
    .update(schema.actor)
    .set({ disabledAt: new Date().toISOString() })
    .where(eq(schema.actor.id, people[2].id));
  expect((await join(left, run)).error.reason).toBe("unknown");
  await bot("work/unlink", { link });
  expect(await rows()).toEqual([]);
});

it("keeps Stop and cards with the person they belonged to", async () => {
  const { agent, stream, send, link } = await start();
  const { run } = (await send(peer)).data;
  const add = (await send(guest, { add: run })).data.run;
  await join(add, run, "joined");
  expect((await bot("work/stop", { chat: guest, run })).data.sent).toBe(false);
  await answer(run, {
    joined: [add],
    parts: [{ text: "Which day?", question: card }],
  });
  await stream.until(() => stream.of("workAnswer").length === 1);
  const pick = { chat: guest, link, thread: "5", ref: "90", text: "Today" };
  expect((await bot("work/send", { ...pick, replyTo: run })).error.reason).toBe(
    "not_yours",
  );
  expect(
    (await bot("work/send", { ...pick, chat: peer, replyTo: run })).status,
  ).toBe(200);
  await agent.until(() => agent.of("work").length === 3);
});

it("deletes the bytes of a joined message with the answer", async () => {
  const { agent, send, link } = await start();
  const { run } = (await send(home)).data;
  const own = crypto.randomUUID();
  const meta = {
    run: own,
    chat: peer,
    link,
    thread: "5",
    ref: "77",
    part: "77",
    name: "privateMarker.txt",
    mime: "text/plain",
    kind: "document",
  };
  const { data } = await request(credential, "files/put", "", {
    headers: {
      authorization: `Bearer ${credential}`,
      "content-type": "application/octet-stream",
      "x-line-meta": Buffer.from(JSON.stringify(meta)).toString("base64url"),
    },
    body: "privateMarker bytes",
  }).then((r) => r.json());
  const item = { id: data.id, part: "77", caption: "", forwarded: false };
  const add = await send(peer, {
    ref: "77",
    add: run,
    run: own,
    items: [item],
  });
  expect(add.data).toMatchObject({ run: own, add: "sent" });
  await agent.until(() => agent.of("work").length === 2);
  expect(agent.of("work")[1].files).toHaveLength(1);
  await answer(run, { joined: [own] });
  expect(await database.db.select().from(lineFile)).toEqual([]);
});

it("continues a turn cut short once, only for its asker, not after a reset", async () => {
  const { agent, stream, send } = await start();
  const { run } = (await send(peer)).data;
  await answer(run, { resume: true });
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0].resume).toBe(true);
  await bot("work/done", { run });
  const go = { resume: run, text: "continue" };
  expect((await send(home, go)).error.reason).toBe("not_yours");
  expect((await send(peer, { ...go, thread: "6" })).error.reason).toBe(
    "not_yours",
  );
  const { data: elsewhere } = await bot("work/link", {
    chat: home,
    group: "-22",
    agent: "desk",
    title: "Other group",
  });
  expect((await send(peer, { ...go, link: elsewhere.link })).error.reason).toBe(
    "unknown",
  );
  const first = await send(peer, go);
  expect(first.status).toBe(200);
  expect((await send(peer, go)).data.run).toBe(first.data.run);
  await agent.until(() => agent.of("work").length === 2);
  expect(agent.of("work")[1]).toMatchObject({ text: "continue", thread: "5" });
  const plain = (await send(peer)).data.run;
  await answer(plain);
  expect((await send(peer, { ...go, resume: plain })).error.reason).toBe(
    "unknown",
  );
  const cut = (await send(peer)).data.run;
  await answer(cut, { resume: true });
  const { link } = agent.of("work")[0];
  await bot("work/new", { chat: guest, link, thread: "5" });
  expect((await send(peer, { ...go, resume: cut })).error.reason).toBe(
    "unknown",
  );
});

it("continues in the person's own conversation if the turn was there", async () => {
  const { agent, send } = await start();
  const { run } = (await send(peer, { own: true })).data;
  await answer(run, { resume: true });
  await send(peer, { resume: run, text: "continue" });
  await agent.until(() => agent.of("work").length === 2);
  const [cut, next] = agent.of("work");
  expect(next.own).toBe(cut.own);
});

it("keeps a person's own conversation apart from the shared one and from others", async () => {
  const { agent, stream, send, link } = await start();
  const shared = (await send(peer)).data.run;
  const mine = (await send(peer, { own: true })).data.run;
  const theirs = (await send(guest, { own: true })).data.run;
  await agent.until(() => agent.of("work").length === 3);
  const [a, b, c] = agent.of("work");
  expect(a).not.toHaveProperty("own");
  expect(b.own).not.toBe(c.own);
  // Nothing joins across conversations.
  for (const [from, more] of [
    [peer, { add: mine }],
    [peer, { add: shared, own: true }],
    [peer, { add: theirs, own: true }],
    [guest, { add: mine, own: true }],
  ] as const)
    expect((await send(from, more)).data.add).toBe("late");
  expect((await send(peer, { add: mine, own: true })).data.add).toBe("sent");
  // One card each. A new one elsewhere or a reset leaves the others open.
  for (const run of [mine, theirs, shared])
    await answer(run, { parts: [{ text: "?", question: card }] });
  const open = async () =>
    (await rows()).filter((r) => r.questionOpen).map((r) => r.id);
  expect((await open()).sort()).toEqual([mine, theirs, shared].sort());
  const reset = { chat: peer, link, thread: "5", own: true };
  expect((await bot("work/new", reset)).data.sent).toBe(true);
  await agent.until(() => agent.of("workNew").length === 1);
  expect(agent.of("workNew")).toEqual([{ link, thread: "5", own: b.own }]);
  expect((await open()).sort()).toEqual([theirs, shared].sort());
  await bot("work/new", { chat: peer, link, thread: "5" });
  await agent.until(() => agent.of("workNew").length === 2);
  expect(agent.of("workNew")[1]).toEqual({ link, thread: "5" });
  expect(await open()).toEqual([theirs]);
  // The reply to a card stays in the conversation of the card.
  const reply = await send(guest, { replyTo: theirs });
  await agent.until(() =>
    agent.of("work").some((r) => r.run === reply.data.run),
  );
  expect(agent.of("work").find((r) => r.run === reply.data.run)).toMatchObject({
    own: c.own,
    replyTo: theirs,
  });
  expect(stream.state.raw).not.toContain(b.own);
});

it("lets only talk end without an answer", async () => {
  const { agent, stream, send } = await start();
  const asked = (await send(peer)).data.run;
  const talk = (await send(peer, { quiet: true })).data.run;
  await agent.until(() => agent.of("work").length === 2);
  expect(agent.of("work").map((r) => r.quiet)).toEqual([undefined, true]);
  const silence = { parts: [], silent: true };
  expect((await answer(asked, silence)).error.reason).toBe("input");
  expect((await answer(talk, { parts: [] })).error.reason).toBe("input");
  expect((await answer(talk, { silent: true })).error.reason).toBe("input");
  expect((await answer(talk, silence)).data.accepted).toBe(true);
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0]).toMatchObject({
    run: talk,
    parts: [],
    silent: true,
  });
  // An older bot could only show an empty message. It never hears of it.
  await stream.close();
  const old = await listen(credential, `stream?${base}`);
  await quiet();
  expect(old.of("workAnswer")).toEqual([]);
});

it("hands the counts of a run to the bot and forgets them on delivery", async () => {
  const { stream, send } = await start();
  const { run } = (await send(peer)).data;
  const used = { in: 10, cached: 5, out: 3, usd: 0.1, ms: 900 };
  await answer(run, { used: { ...used, note: "privateMarker" } });
  await stream.until(() => stream.of("workAnswer").length === 1);
  expect(stream.of("workAnswer")[0].used).toEqual(used);
  expect(stream.state.raw).not.toContain("privateMarker");
  await bot("work/done", { run });
  expect(await row(run)).toMatchObject({ used: null, answer: null });
});

it("sends an older listener nothing new and never runs an own or quiet message there", async () => {
  const { agent, stream, send, link } = await start(base);
  for (const more of [{ own: true }, { quiet: true }])
    expect((await send(peer, more)).error.reason).toBe("no_agent");
  expect(
    (await bot("work/new", { chat: peer, link, thread: "5", own: true })).data
      .sent,
  ).toBe(false);
  await agent.close();
  // Offline, an own request waits. Talk from hours ago needs no answer.
  expect((await send(peer, { quiet: true })).error.reason).toBe("no_agent");
  const own = await send(peer, { own: true });
  expect(own.data.online).toBe(false);
  const plain = (await send(peer)).data.run;
  const old = await listener(base);
  await old.until(() => old.of("work").length === 1);
  await quiet();
  expect(old.of("work").map((r) => r.run)).toEqual([plain]);
  expect(Object.keys(old.of("work")[0]).sort()).toEqual([
    "at",
    "from",
    "link",
    "run",
    "text",
    "thread",
    "workQuestions",
  ]);
  expect(old.of("workNew")).toEqual([]);
  expect(stream.of("workAdded")).toEqual([]);
});

it("offers an older bot nothing new and refuses its new fields", async () => {
  const { agent, stream, send, link } = await start(all, base);
  expect(stream.of("ready")[0]).not.toHaveProperty("workAdd");
  const { run } = (await send(peer)).data;
  for (const more of [
    { add: run },
    { own: true },
    { quiet: true },
    { resume: run },
  ])
    expect((await send(peer, more)).error.reason).toBe("input");
  expect(
    (await bot("work/new", { chat: peer, link, own: true })).error.reason,
  ).toBe("input");
  await agent.until(() => agent.of("work").length === 1);
  for (const key of ["workAdd", "workTalk"])
    expect(agent.of("work")[0]).not.toHaveProperty(key);
  await answer(run, { resume: true, used: { ms: 5 } });
  await stream.until(() => stream.of("workAnswer").length === 1);
  for (const key of ["resume", "used", "silent", "joined"])
    expect(stream.of("workAnswer")[0]).not.toHaveProperty(key);
});

it("refuses contradictory fields", async () => {
  const { send } = await start();
  const { run } = (await send(peer)).data;
  for (const more of [
    { add: run, resume: run },
    { add: run, replyTo: run },
    { quiet: true, resume: run },
    { own: false },
    { quiet: "yes" },
    { add: "privateMarker" },
  ]) {
    const { error } = await send(peer, more);
    expect(error.reason).toBe("input");
    expect(JSON.stringify(error)).not.toContain("privateMarker");
  }
});
