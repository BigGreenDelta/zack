import {
  type Actor,
  callOp,
  EventBus,
  type LiveEvent,
  type OpContext,
  type OpInput,
  type OpName,
  provisionActor,
  schema,
} from "@zack/core";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { eq, sql } from "drizzle-orm";
import {
  afterAll,
  afterEach,
  beforeAll,
  beforeEach,
  expect,
  it,
  vi,
} from "vitest";
import { lineOpen, lineTiming } from "../../../../packages/core/src/line";
import { lineHeartbeat } from "./line.server";
import { chat, doorOf, quiet } from "./line-test";

/**
 * The door of the Telegram line over HTTP: a bot with nothing but the line
 * credential, listeners with their agents' own sign-in, and Zack's own page.
 * The messages go through the author's relay, so this also fails when an
 * update takes the relay away.
 */
const state = vi.hoisted(() => ({
  runtime: undefined as unknown,
  push: undefined as OpContext["push"],
}));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

let database: Awaited<ReturnType<typeof createTestDb>>;
let bus: EventBus;
let credential: string;
const actors: Record<string, Actor> = {};
const tokens: Record<string, string> = {};
const { post, listen, request } = doorOf(() => ({
  db: database.db,
  bus,
  push: state.push,
}));

const ctx = (who: string, more: Partial<OpContext> = {}): OpContext => ({
  db: database.db,
  bus,
  actor: actors[who],
  via: "ui",
  now: new Date(),
  ...more,
});
const op = <N extends OpName>(
  who: string,
  name: N,
  input: OpInput<N>,
  more?: Partial<OpContext>,
) => callOp(ctx(who, more), name, input);
const reload = async (who: string) => {
  [actors[who]] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.id, actors[who].id));
};
const bot = (path: string, body: unknown = {}) => post(credential, path, body);
const codeOf = (link: string) =>
  new URL(link).searchParams.get("start") as string;
const newCode = async (who: string, more?: Partial<OpContext>) =>
  codeOf(
    (await op(who, "line.connect", { timeZone: "Europe/Berlin" }, more)).link,
  );
const connect = async (who: string, id: string) => {
  const got = await bot("link", {
    chat: chat(id),
    code: await newCode(who),
    name: who,
    username: `${who}_example`,
  });
  expect(got.status).toBe(200);
  return got.data;
};
const instance = "test-instance-1";
const agentStream = (who: string, query = `instance=${instance}`) =>
  listen(tokens[who], `agent/stream?${query}`);
const refusedWith = (status: number, reason: string) => ({
  status,
  error: { reason, message: expect.any(String) },
});

const miasChat = "700100200";
const leosChat = "700100300";

const logged: string[] = [];
beforeAll(() => {
  vi.stubEnv("BETTER_AUTH_URL", "https://zack.example.test");
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret-00");
  for (const level of ["log", "info", "warn", "error"] as const)
    vi.spyOn(console, level).mockImplementation((...parts) => {
      logged.push(parts.map(String).join(" "));
    });
});

beforeEach(async () => {
  vi.stubEnv("ZACK_LINE_EVENTS", undefined);
  vi.stubEnv("ZACK_LINE_WORK", undefined);
  vi.stubEnv("ZACK_LINE_FILES", undefined);
  database = await createTestDb();
  // As if this server had been running for long.
  lineTiming.startedAt = 0;
  bus = new EventBus();
  state.runtime = { db: database.db, bus };
  const { db } = database;
  const users = await db
    .insert(schema.user)
    .values(
      ["ada", "mia", "leo"].map((id) => ({
        id,
        name: id,
        email: `${id}@example.test`,
      })),
    )
    .returning();
  for (const user of users) actors[user.id] = await provisionActor(db, user);
  await enableTestAreas(db);
  const owned = { desk: "mia", laptop: "mia", scout: "leo" };
  for (const [handle, owner] of Object.entries(owned)) {
    await op(owner, "agent.create", { handle });
    [actors[handle]] = await db
      .select()
      .from(schema.actor)
      .where(eq(schema.actor.handle, handle));
  }
  for (const [who, owner] of [
    ...Object.entries(owned),
    ["mia", "mia"],
    ["leo", "leo"],
  ])
    tokens[who] = (
      await op(owner, "token.create", { name: `Test ${who}`, actor: who })
    ).token;
  credential = (await op("ada", "line.credential", {})).secret;
  expect(credential).toMatch(/^zl_[A-Za-z0-9_-]{43}$/);
  expect((await bot("bot", { username: "@example_zack_bot" })).data).toEqual({
    username: "example_zack_bot",
    files: 1,
    events: 1,
    work: 1,
    workJobs: 1,
    workDrafts: 1,
    textLimit: 4000,
    heartbeatMs: 20_000,
    awayMs: 10_000,
  });
}, 60_000);
afterEach(async () => {
  lineOpen.bot?.close();
  for (const stream of lineOpen.agents.values()) stream.close();
  state.push = undefined;
  lineTiming.awayMs = 10_000;
  lineTiming.returnMs = 25_000;
  lineHeartbeat.ms = 20_000;
  await database.close();
});
afterAll(() => {
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
});

it("links two members and carries their messages both ways, apart", async () => {
  expect(await connect("mia", miasChat)).toEqual({
    member: { handle: "mia", name: "mia", language: "en" },
    settings: {
      linkId: expect.any(String),
      linkedAt: expect.any(String),
      agent: null,
      from: "08:00",
      to: "22:00",
      morning: "08:30",
      timeZone: "Europe/Berlin",
      language: "en",
    },
  });
  await connect("leo", leosChat);
  const stream = await listen(credential, "stream");
  expect(stream.of("ready")[0].chats).toHaveLength(2);

  // Nobody listens yet.
  expect(
    await bot("send", { chat: chat(miasChat), ref: "1", text: "Hello?" }),
  ).toMatchObject(refusedWith(409, "no_agent"));

  const desk = await agentStream("desk");
  expect(desk.of("ready")[0]).toMatchObject({
    agent: { handle: "desk" },
    person: { handle: "mia", language: "en" },
    linked: true,
  });
  const scout = await agentStream("scout");
  const sent = await bot("send", {
    chat: chat(miasChat),
    ref: "2",
    text: "What is on my list?",
  });
  expect(sent).toMatchObject({
    status: 200,
    data: { agent: { handle: "desk" }, online: true },
  });
  await desk.until(() => desk.texts().length === 1);
  expect(desk.of("message")[0]).toMatchObject({
    id: sent.data.id,
    text: "What is on my list?",
    from: "telegram",
    replyTo: null,
  });
  expect(
    (await post(tokens.desk, "agent/taken", { id: sent.data.id })).data,
  ).toEqual({ taken: true });
  await stream.until(() => stream.of("taken").length === 1);
  expect(stream.of("taken")[0]).toEqual({
    chat: chat(miasChat),
    id: sent.data.id,
    ref: "2",
    agent: { handle: "desk", name: actors.desk.name },
  });

  const answer = await post(tokens.desk, "agent/answer", {
    text: "Two tasks.",
    ref: "a.1",
    replyTo: sent.data.id,
  });
  expect(answer.data).toEqual({ id: expect.any(String), linked: true });
  await post(tokens.scout, "agent/answer", { text: "For Leo.", ref: "b.1" });
  await stream.until(() => stream.texts().length === 2);
  expect(stream.of("message")).toMatchObject([
    {
      chat: chat(miasChat),
      id: answer.data.id,
      agent: { handle: "desk" },
      several: false,
      text: "Two tasks.",
      replyTo: { id: sent.data.id, ref: "2" },
    },
    { chat: chat(leosChat), agent: { handle: "scout" }, replyTo: null },
  ]);
  expect(scout.texts()).toEqual([]);

  // In Zack the message is an ordinary one, with where it came from.
  const [row] = await database.db
    .select()
    .from(schema.relayMessage)
    .where(eq(schema.relayMessage.id, sent.data.id));
  expect(row.metadata).toMatchObject({ via: "telegram", ref: "2" });
  await Promise.all([stream.close(), desk.close(), scout.close()]);
});

it("keeps strangers, used and expired codes and other chats out", async () => {
  const stranger = chat("700100999");
  for (const path of ["send", "today", "cards", "agents", "settings"])
    expect(
      await bot(path, { chat: stranger, ref: "1", text: "Hi" }),
      path,
    ).toMatchObject(refusedWith(403, "not_linked"));
  expect(
    await bot("press", {
      chat: stranger,
      op: "inbox.clear",
      input: { id: "x" },
    }),
  ).toMatchObject(refusedWith(403, "not_linked"));
  expect(
    await bot("delivered", { chat: stranger, id: crypto.randomUUID() }),
  ).toMatchObject(refusedWith(403, "not_linked"));

  const use = (code: string, id = miasChat) =>
    bot("link", { chat: chat(id), code, name: "Mia" });
  expect(await use("wrong")).toMatchObject(refusedWith(404, "code"));
  const code = await newCode("mia");
  expect((await use(code)).status).toBe(200);
  // Used once, not by the same chat and not by another.
  expect(await use(code)).toMatchObject(refusedWith(404, "code"));
  expect(await use(code, leosChat)).toMatchObject(refusedWith(404, "code"));
  // Older than ten minutes.
  const late = await newCode("leo", {
    now: new Date(Date.now() - 10 * 60_000 - 1000),
  });
  expect(await use(late, leosChat)).toMatchObject(refusedWith(404, "code"));
  // A new code ends the last one.
  const [first, second] = [await newCode("leo"), await newCode("leo")];
  expect(await use(first, leosChat)).toMatchObject(refusedWith(404, "code"));
  expect((await use(second, leosChat)).status).toBe(200);
  // Two bots with one code: only one wins.
  const raced = await newCode("leo");
  const both = await Promise.all([use(raced, "5551"), use(raced, "5552")]);
  expect(both.map(({ status }) => status).sort()).toEqual([200, 404]);
  // A group has no rules yet.
  expect(
    await bot("link", {
      chat: { kind: "group", id: "-100200" },
      code: await newCode("ada"),
      name: "All",
    }),
  ).toMatchObject(refusedWith(422, "input"));
});

it("tells the member in Zack, moves with a new link and ends at once", async () => {
  await connect("mia", miasChat);
  const notices = async () =>
    (await op("mia", "inbox.list", { includeAllKinds: true })).filter(
      ({ title }) => title?.startsWith("Telegram is connected"),
    );
  expect(await notices()).toMatchObject([
    { title: expect.stringContaining("mia (@mia_example)") },
  ]);
  const shown = await op("mia", "line.show", {});
  expect(shown).toMatchObject({
    bot: "example_zack_bot",
    account: { name: "mia", username: "mia_example" },
    credential: null,
  });
  await op("mia", "line.update", { from: "09:15", morning: null });

  const stream = await listen(credential, "stream");
  // Another account of the same member: the old chat is out.
  expect(await connect("mia", "700100201")).toMatchObject({
    settings: { from: "09:15", morning: null },
  });
  await stream.until(() => stream.of("unlinked").length === 1);
  expect(stream.of("unlinked")).toEqual([{ chat: chat(miasChat) }]);
  expect(await bot("today", { chat: chat(miasChat) })).toMatchObject(
    refusedWith(403, "not_linked"),
  );
  // The same account for another member: it is theirs alone now.
  await connect("leo", "700100201");
  expect((await op("mia", "line.show", {})).account).toBeNull();
  await quiet();
  expect(stream.of("unlinked")).toHaveLength(1);

  await op("leo", "line.disconnect", {});
  await stream.until(() => stream.of("unlinked").length === 2);
  expect(
    await bot("send", { chat: chat("700100201"), ref: "1", text: "Hi" }),
  ).toMatchObject(refusedWith(403, "not_linked"));
  // From Telegram, and again for a chat that is gone.
  await connect("mia", miasChat);
  for (let i = 0; i < 2; i++)
    expect((await bot("unlink", { chat: chat(miasChat) })).data).toEqual({
      unlinked: true,
    });
  expect((await op("mia", "line.show", {})).account).toBeNull();
  await stream.close();
});

it("holds the own-person rule in both directions", async () => {
  await connect("mia", miasChat);
  await connect("leo", leosChat);
  const [desk, laptop, scout] = [
    await agentStream("desk"),
    await agentStream("laptop"),
    await agentStream("scout"),
  ];
  const stream = await listen(credential, "stream");
  const mia = chat(miasChat);
  // By name, by reply and in the settings: only an agent of one's own.
  expect(
    await bot("send", { chat: mia, ref: "1", text: "Hi", agent: "scout" }),
  ).toMatchObject(refusedWith(403, "not_yours"));
  const foreign = await post(tokens.scout, "agent/answer", {
    text: "For Leo.",
    ref: "s1",
  });
  expect(
    await bot("send", {
      chat: mia,
      ref: "2",
      text: "Hi",
      replyTo: foreign.data.id,
    }),
  ).toMatchObject(refusedWith(403, "not_yours"));
  expect(
    await bot("settings", { chat: mia, set: { agent: "scout" } }),
  ).toMatchObject(refusedWith(403, "not_yours"));
  expect(
    await bot("delivered", { chat: mia, id: foreign.data.id }),
  ).toMatchObject(refusedWith(404, "unknown"));
  expect(
    (await bot("agents", { chat: mia })).data.agents.map(
      ({ handle }: { handle: string }) => handle,
    ),
  ).toEqual(["desk", "laptop"]);

  // An agent names no recipient; a field for one changes nothing.
  await post(tokens.scout, "agent/answer", {
    text: "Still for Leo.",
    ref: "s2",
    to: "mia",
    recipient: "mia",
    channel: `dm:${actors.mia.id}:${actors.scout.id}`,
  });
  // Somebody else's agent writes to Mia inside Zack: not for Telegram.
  const { sendRelayMessage, dmChannel } = await import(
    "../../../../packages/core/src/relay"
  );
  await sendRelayMessage(ctx("scout", { via: "api" }), {
    channel: dmChannel(actors.scout.id, actors.mia.id),
    body: "Hello Mia, from Leo's agent.",
  });
  // And Leo writes to Mia's agent: not for her listener.
  const fromLeo = await sendRelayMessage(ctx("leo"), {
    channel: dmChannel(actors.leo.id, actors.desk.id),
    body: "Do something for me.",
  });
  expect(
    await post(tokens.desk, "agent/taken", { id: fromLeo.id }),
  ).toMatchObject(refusedWith(404, "unknown"));
  await stream.until(() => stream.texts().length === 2);
  await quiet();
  expect(stream.of("message").map((one) => one.chat.id)).toEqual([
    leosChat,
    leosChat,
  ]);
  expect(desk.texts()).toEqual([]);

  // Both of Mia's agents may write, and a reply goes back to its writer.
  const other = await post(tokens.laptop, "agent/answer", {
    text: "The build is done.",
    ref: "l1",
  });
  await stream.until(() => stream.texts().length === 3);
  expect(stream.of("message")[2]).toMatchObject({
    chat: mia,
    several: true,
    agent: { handle: "laptop" },
  });
  expect(
    await bot("send", {
      chat: mia,
      ref: "3",
      text: "Thanks",
      replyTo: other.data.id,
    }),
  ).toMatchObject({ data: { agent: { handle: "laptop" } } });
  await laptop.until(() => laptop.texts().length === 1);
  expect(laptop.of("message")[0].replyTo).toEqual({
    id: other.data.id,
    text: "The build is done.",
  });
  // What Mia writes in Zack itself reaches her listener too.
  await sendRelayMessage(ctx("mia"), {
    channel: dmChannel(actors.mia.id, actors.desk.id),
    body: "From the app.",
  });
  await desk.until(() => desk.texts().length === 1);
  expect(desk.of("message")[0].from).toBe("zack");
  // Another choice of agent, from Telegram and from Zack.
  expect(
    (await bot("settings", { chat: mia, set: { agent: "@laptop" } })).data
      .agent,
  ).toBe("laptop");
  expect((await op("mia", "line.update", { agent: null })).agent).toBe("desk");
  await Promise.all([desk, laptop, scout, stream].map((one) => one.close()));
});

it("lets only an agent with a person of its own listen", async () => {
  const stream = (token: string | null, query = `instance=${instance}`) =>
    request(token, `agent/stream?${query}`).then(async (response) => ({
      status: response.status,
      error: (await response.json()).error,
    }));
  expect(await stream(null)).toMatchObject(refusedWith(401, "sign_in"));
  expect(await stream("zk_wrong")).toMatchObject(refusedWith(401, "sign_in"));
  expect(await stream(credential)).toMatchObject(refusedWith(401, "sign_in"));
  expect(await stream(tokens.mia)).toMatchObject(refusedWith(403, "not_agent"));
  expect(await stream(tokens.desk, "instance=no")).toMatchObject(
    refusedWith(422, "input"),
  );
  await database.db
    .update(schema.actor)
    .set({ ownerId: null })
    .where(eq(schema.actor.id, actors.laptop.id));
  expect(await stream(tokens.laptop)).toMatchObject(
    refusedWith(403, "not_agent"),
  );
  for (const path of ["agent/answer", "agent/taken", "agent/event"])
    expect(
      await post(tokens.mia, path, { text: "x", ref: "1", id: "x" }),
    ).toMatchObject(refusedWith(403, "not_agent"));
  // And nobody but the bot on the bot's side.
  for (const token of [null, tokens.desk, tokens.mia, "zl_wrong"])
    for (const path of [
      "bot",
      "link",
      "unlink",
      "send",
      "event",
      "delivered",
      "agents",
      "settings",
      "today",
      "cards",
      "press",
      "nothing",
    ])
      expect(
        await post(token, path, { chat: chat(miasChat) }),
        path,
      ).toMatchObject(refusedWith(401, "credential"));
  expect((await request(tokens.desk, "stream")).status).toBe(401);
  expect(await bot("nothing")).toMatchObject(refusedWith(404, "unknown"));
  expect(await post(tokens.desk, "agent/nothing")).toMatchObject(
    refusedWith(404, "unknown"),
  );
});

it("has one listener per agent, and a new one can take its place", async () => {
  const first = await agentStream("desk");
  const refused = await request(
    tokens.desk,
    "agent/stream?instance=another-machine",
  );
  expect(refused.status).toBe(409);
  expect((await refused.json()).error.reason).toBe("listening");
  // The same one after a lost network, without a word.
  const again = await agentStream("desk");
  await first.ended();
  expect(first.of("replaced")).toEqual([]);
  const second = await agentStream("desk", "instance=another-machine&take=1");
  await again.ended();
  expect(again.of("replaced")).toEqual([{}]);
  expect((await op("mia", "line.show", {})).agents[0]).toMatchObject({
    handle: "desk",
    online: true,
  });
  await second.close();
  expect((await op("mia", "line.show", {})).agents[0].online).toBe(false);
});

it("replays what was not confirmed, and nothing from before the link", async () => {
  const early = await agentStream("desk");
  await early.close();
  await post(tokens.desk, "agent/answer", { text: "Too early.", ref: "0" });
  await connect("mia", miasChat);
  const mia = chat(miasChat);
  const say = (text: string, ref: string) =>
    post(tokens.desk, "agent/answer", { text, ref });
  const ids = [];
  for (const n of ["1", "2", "3"]) ids.push((await say(`No. ${n}`, n)).data.id);
  // A repeated call stores nothing twice.
  expect((await say("No. 3", "3")).data.id).toBe(ids[2]);

  let stream = await listen(credential, "stream");
  await stream.until(() => stream.texts().length === 3);
  expect(stream.texts()).toEqual(["No. 1", "No. 2", "No. 3"]);
  await stream.close();
  await bot("delivered", { chat: mia, id: ids[1] });
  stream = await listen(credential, "stream");
  await stream.until(() => stream.texts().length === 1);
  expect(stream.texts()).toEqual(["No. 3"]);
  // Read in Telegram is read in Zack; confirming an older one moves nothing.
  await bot("delivered", { chat: mia, id: ids[0] });
  const unread = await database.db
    .select({ body: schema.relayMessage.body })
    .from(schema.relayUnread)
    .innerJoin(
      schema.relayMessage,
      eq(schema.relayMessage.id, schema.relayUnread.messageId),
    )
    .where(eq(schema.relayUnread.actorId, actors.mia.id));
  expect(unread.map(({ body }) => body).sort()).toEqual([
    "No. 3",
    "Too early.",
  ]);
  // A second bot connection ends the first.
  const next = await listen(credential, "stream");
  await stream.ended();
  await next.until(() => next.texts().length === 1);
  await next.close();

  // The listener's side: kept while it is away, twice sent is one message.
  const send = (ref: string, text: string) =>
    bot("send", { chat: mia, ref, text });
  const one = await send("11", "First");
  expect(one.data.online).toBe(false);
  expect((await send("11", "First")).data.id).toBe(one.data.id);
  const [a, b] = await Promise.all([
    send("12", "Second"),
    send("12", "Second"),
  ]);
  expect(a.data.id).toBe(b.data.id);
  let desk = await agentStream("desk");
  await desk.until(() => desk.texts().length === 2);
  expect(desk.texts()).toEqual(["First", "Second"]);
  await post(tokens.desk, "agent/taken", { id: one.data.id });
  await desk.close();
  desk = await agentStream("desk");
  await desk.until(() => desk.texts().length === 1);
  expect(desk.texts()).toEqual(["Second"]);
  await desk.close();
});

it("says when an open listener does not take a message", async () => {
  lineTiming.awayMs = 60;
  await connect("mia", miasChat);
  const desk = await agentStream("desk");
  const stream = await listen(credential, "stream");
  const send = (ref: string) =>
    bot("send", { chat: chat(miasChat), ref, text: "Are you there?" });
  const sent = await send("1");
  expect(sent.data.online).toBe(true);
  await stream.until(() => stream.of("away").length === 1);
  expect(stream.of("away")[0]).toMatchObject({ id: sent.data.id, ref: "1" });
  // The next one is told at once.
  expect((await send("2")).data.online).toBe(false);
  await desk.until(() => desk.texts().length === 2);
  await post(tokens.desk, "agent/taken", { id: desk.of("message")[1].id });
  await stream.until(() => stream.of("taken").length === 2);
  expect(stream.of("taken").map(({ ref }) => ref)).toEqual(["1", "2"]);
  await Promise.all([desk.close(), stream.close()]);
});

it("calls nobody offline before a listener had time to come back", async () => {
  await connect("mia", miasChat);
  await agentStream("desk").then((one) => one.close());
  const stream = await listen(credential, "stream");
  const send = (ref: string) =>
    bot("send", { chat: chat(miasChat), ref, text: "Are you there?" });
  expect((await send("1")).data.online).toBe(false);
  // The server starts now; the bot is back before the listener.
  lineTiming.awayMs = 60;
  lineTiming.returnMs = 1_500;
  lineTiming.startedAt = Date.now();
  lineOpen.returned.clear();
  const sent = await send("2");
  expect(sent.data.online).toBe(true);
  // Zack knew this one from before its stop: it gets its word too, once.
  expect((await send("1")).data.online).toBe(true);
  expect((await send("1")).data.online).toBe(true);
  await new Promise((resolve) => setTimeout(resolve, 400));
  expect(stream.of("away")).toEqual([]);
  await stream.until(() => stream.of("away").length === 2);
  await quiet();
  expect(
    stream
      .of("away")
      .map(({ ref }) => ref)
      .sort(),
  ).toEqual(["1", "2"]);
  expect((await send("3")).data.online).toBe(false);
  // One that was back and left again gets no more time.
  lineTiming.returnMs = 60_000;
  expect((await send("4")).data.online).toBe(true);
  await agentStream("desk").then((one) => one.close());
  expect((await send("5")).data.online).toBe(false);
  await stream.close();
});

it("says in the answer of send that something was made unreadable", async () => {
  await connect("mia", miasChat);
  await agentStream("desk").then((one) => one.close());
  const send = async (ref: string, text: string) =>
    (await bot("send", { chat: chat(miasChat), ref, text })).data.redacted;
  expect(await send("1", "The door is green.")).toBe(false);
  const secret = "See http://a:b@example.test/";
  expect(await send("2", secret)).toBe(true);
  // The same when the bot asks again.
  expect(await send("2", secret)).toBe(true);
});

it("leaves the line about a voice message out of a preview, not out of the message", async () => {
  await connect("mia", miasChat);
  await agentStream("desk").then((one) => one.close());
  const text =
    "[Voice message, 0:07. Transcribed by the bot with example-model on its own speech server. Words can be misheard.]\nCall Bob";
  const { data } = await bot("send", {
    chat: chat(miasChat),
    ref: "1",
    text,
  });
  const [row] = await database.db
    .select()
    .from(schema.relayMessage)
    .where(eq(schema.relayMessage.id, data.id));
  expect(row.body).toBe(text);
  const [signal] = await database.db.select().from(schema.agentSignal);
  expect(signal.message).toContain(": Call Bob · ");
});

it("words Zack's own sentences on a card in the member's language", async () => {
  await connect("mia", miasChat);
  await op("mia", "language.set", { language: "de" });
  await op(
    "desk",
    "request.approval",
    {
      payload: {
        kind: "send-external",
        target: "Letter to the plumber",
        values: [{ name: "text", value: "Please come on Monday." }],
      },
      deadline: new Date(Date.now() + 3_600_000).toISOString(),
    } as never,
    { via: "api" },
  );
  const { requests } = (await bot("cards", { chat: chat(miasChat) })).data;
  expect(requests).toMatchObject([
    {
      from: "desk",
      question: {
        question: "Letter to the plumber",
        activity: "Warte auf deine Freigabe.",
        fallback: "Ich führe den Schritt nicht aus.",
      },
      approval: {
        payload: { values: [{ value: "Please come on Monday." }] },
      },
    },
  ]);
});

it("tells the bot and a listener that a member reads Russian, and an older listener English", async () => {
  await op("mia", "language.set", { language: "ru" });
  expect(await connect("mia", miasChat)).toMatchObject({
    member: { language: "ru" },
    settings: { language: "ru" },
  });
  const old = await agentStream("desk");
  expect(old.of("ready")[0].person.language).toBe("en");
  const laptop = await agentStream("laptop", `instance=${instance}&ru=1`);
  expect(laptop.of("ready")[0].person.language).toBe("ru");
});

it("ends for a member who is switched off, for good", async () => {
  await connect("mia", miasChat);
  const desk = await agentStream("desk");
  const stream = await listen(credential, "stream");
  const spare = await newCode("mia");
  await op("ada", "actor.update", { handle: "mia", disabled: true });
  await stream.until(() => stream.of("unlinked").length === 1);
  await desk.ended();
  expect(
    await bot("send", { chat: chat(miasChat), ref: "1", text: "Hi" }),
  ).toMatchObject(refusedWith(403, "not_linked"));
  expect(
    await bot("link", { chat: chat(miasChat), code: spare, name: "Mia" }),
  ).toMatchObject(refusedWith(404, "code"));
  expect(
    (await post(tokens.desk, "agent/answer", { text: "Hi", ref: "1" })).status,
  ).toBeGreaterThanOrEqual(401);
  await op("ada", "actor.update", { handle: "mia", disabled: false });
  expect(await bot("today", { chat: chat(miasChat) })).toMatchObject(
    refusedWith(403, "not_linked"),
  );
  await stream.close();
});

it("ends for a member who was switched off while the bot was away", async () => {
  await connect("mia", miasChat);
  for (const disabled of [true, false])
    await op("ada", "actor.update", { handle: "mia", disabled });
  expect(await bot("agents", { chat: chat(miasChat) })).toMatchObject(
    refusedWith(403, "not_linked"),
  );
});

it("ends an old credential with a new one, made by the owner alone", async () => {
  const stream = await listen(credential, "stream");
  const old = credential;
  for (const who of ["mia", "leo"])
    await expect(op(who, "line.credential", {})).rejects.toMatchObject({
      code: "forbidden",
    });
  // Not through a token and not by an agent, whoever it belongs to.
  for (const name of [
    "line.show",
    "line.connect",
    "line.disconnect",
    "line.credential",
  ] as const)
    for (const [who, via] of [
      ["ada", "api"],
      ["ada", "cli"],
      ["desk", "api"],
    ] as const)
      await expect(op(who, name, {}, { via }), name).rejects.toMatchObject({
        code: "forbidden",
      });
  expect((await op("ada", "line.show", {})).credential).toMatchObject({
    connected: true,
    seenAt: expect.any(String),
  });
  credential = (await op("ada", "line.credential", {})).secret;
  await stream.ended();
  expect(await post(old, "agents", { chat: chat(miasChat) })).toMatchObject(
    refusedWith(401, "credential"),
  );
  expect((await request(old, "stream")).status).toBe(401);
  expect((await op("ada", "line.show", {})).credential).toMatchObject({
    connected: false,
    seenAt: null,
  });
  // Undo does not bring an old one back.
  const { rows } = (await database.db.execute(
    sql`select id from event where op = 'line.credential' order by at desc limit 1`,
  )) as unknown as { rows: { id: string }[] };
  await expect(
    op("ada", "history.revert", { id: rows[0].id }),
  ).rejects.toMatchObject({ code: expect.stringMatching(/conflict|valid/) });
  expect((await post(old, "agents", {})).status).toBe(401);
  expect((await post(credential, "agents", {})).status).toBe(422);
  // Only a hash is in the database.
  const kept = JSON.stringify(
    await database.db.execute(sql`select * from ours_line`),
  );
  const events = JSON.stringify(await database.db.select().from(schema.event));
  for (const secret of [old, credential]) {
    expect(kept).not.toContain(secret);
    expect(events).not.toContain(secret);
  }
});

it("leaves nothing to whoever had a replaced credential", async () => {
  await connect("mia", miasChat);
  await connect("leo", leosChat);
  // With only the stolen credential: Mia out, another bot's name, her new code.
  await bot("unlink", { chat: chat(miasChat) });
  await bot("bot", { username: "thief_bot" });
  const thief = chat("700100666");
  const { link } = await op("mia", "line.connect", {});
  expect(link).toContain("https://t.me/thief_bot?");
  expect(
    (await bot("link", { chat: thief, code: codeOf(link), name: "Mia" }))
      .status,
  ).toBe(200);
  const spare = await newCode("leo");

  // Two calls of the thief that wait with their body until it is replaced.
  const old = credential;
  const late = ["bot", "link"].map((path) => {
    let send = (_: unknown) => {};
    const body = new ReadableStream({
      start(controller) {
        send = (value) => {
          controller.enqueue(new TextEncoder().encode(JSON.stringify(value)));
          controller.close();
        };
      },
    });
    const answer = request(old, path, "", {
      body,
      duplex: "half",
    } as RequestInit);
    return { answer, send };
  });
  await quiet();
  const events: LiveEvent[] = [];
  bus.subscribe((event) => events.push(event));
  credential = (await op("ada", "line.credential", {})).secret;
  // The apps of everybody who was connected look again.
  expect(
    events.find((event) => event.op === "line.credential")?.audience?.sort(),
  ).toEqual([actors.ada.id, actors.mia.id, actors.leo.id].sort());

  // Until the real bot is back nobody can connect, and nobody is.
  for (const who of ["mia", "leo"])
    expect(await op(who, "line.show", {})).toMatchObject({
      bot: null,
      account: null,
    });
  await expect(op("mia", "line.connect", {})).rejects.toMatchObject({
    code: "conflict",
  });
  await bot("bot", { username: "example_zack_bot" });
  const code = await newCode("mia");
  late[0].send({ username: "thief_bot" });
  late[1].send({ chat: thief, code, name: "Mia" });
  for (const { answer } of late) expect((await answer).status).toBe(401);
  expect((await op("mia", "line.show", {})).bot).toBe("example_zack_bot");

  for (const one of [thief, chat(miasChat), chat(leosChat)])
    expect(await bot("cards", { chat: one })).toMatchObject(
      refusedWith(403, "not_linked"),
    );
  expect(
    await bot("link", { chat: thief, code: spare, name: "Leo" }),
  ).toMatchObject(refusedWith(404, "code"));
  const stream = await listen(credential, "stream");
  expect(stream.of("ready")[0].chats).toEqual([]);
  await stream.close();
  // Members connect again as before.
  expect(
    (await bot("link", { chat: chat(miasChat), code, name: "Mia" })).status,
  ).toBe(200);
});

it("stores texts the database or the limit would refuse", async () => {
  await connect("mia", miasChat);
  const desk = await agentStream("desk");
  const stream = await listen(credential, "stream");
  const mia = chat(miasChat);
  const send = (ref: string, text: string) =>
    bot("send", { chat: mia, ref, text });
  const answer = (ref: string, text: string) =>
    post(tokens.desk, "agent/answer", { ref, text });
  // A NUL character is left out, on both sides.
  expect((await send("1", "a\0b")).status).toBe(200);
  expect((await answer("1", "c\0d")).status).toBe(200);
  await desk.until(() => desk.texts().length === 1);
  await stream.until(() => stream.texts().length === 1);
  expect([desk.texts(), stream.texts()]).toEqual([["ab"], ["cd"]]);
  for (const say of [send, answer])
    expect(await say("2", "\0")).toMatchObject(refusedWith(422, "input"));
  // "[redacted]" is longer than this password.
  const long = `${"x".repeat(3980)} http://a:b@example`;
  expect((await answer("3", long)).status).toBe(200);
  await stream.until(() => stream.texts().length === 2);
  expect(stream.texts()[1]).toHaveLength(4000);
  expect(stream.texts()[1]).not.toContain("a:b");
  await Promise.all([desk.close(), stream.close()]);
});

it("does not take a new person's answer for a repeated one", async () => {
  const answer = async () =>
    (await post(tokens.desk, "agent/answer", { ref: "same", text: "Hi" })).data;
  const first = await answer();
  expect((await answer()).id).toBe(first.id);
  await database.db
    .update(schema.actor)
    .set({ ownerId: actors.leo.id })
    .where(eq(schema.actor.id, actors.desk.id));
  expect((await answer()).id).not.toBe(first.id);
});

async function watchPush() {
  await database.db.insert(schema.pushSubscription).values({
    actorId: actors.mia.id,
    endpoint: "https://web.push.apple.com/invented",
    p256dh: "invented",
    auth: "invented",
    device: "Browser",
  });
  const pushed = vi.fn(async () => 201);
  state.push = {
    publicKey: "invented",
    origin: "https://zack.example.test",
    send: pushed,
  };
  return pushed;
}

it("leaves web push to Telegram only while the bot is there", async () => {
  await connect("mia", miasChat);
  const pushed = await watchPush();
  const stream = await listen(credential, "stream");
  await post(tokens.desk, "agent/answer", { ref: "1", text: "One" });
  await quiet();
  expect(pushed).not.toHaveBeenCalled();
  await stream.close();
  await post(tokens.desk, "agent/answer", { ref: "2", text: "Two" });
  await vi.waitFor(() => expect(pushed).toHaveBeenCalledTimes(1));
});

it("brings the day and the cards of the member, and presses as them", async () => {
  await connect("mia", miasChat);
  const mia = chat(miasChat);
  await op("mia", "project.create", {
    name: "House",
    slug: "house",
    prefix: "HOUSE",
  });
  await op("mia", "task.create", {
    project: "house",
    title: "Call the plumber",
    assignee: "mia",
    status: "todo",
    plannedOn: "2020-01-02",
    dueOn: "2020-01-02",
  });
  await op("leo", "task.create", {
    title: "Not hers",
    assignee: "leo",
    status: "todo",
    plannedOn: "2020-01-02",
  });
  const asked = await op(
    "desk",
    "request.ask",
    {
      to: "mia",
      activity: "Painting the door.",
      blocker: "Two colours fit.",
      question: "Which colour?",
      options: ["Red", "Blue"],
      recommended: "Red",
      reason: "It matches.",
      fallback: "I take red.",
      deadline: new Date(Date.now() + 3_600_000).toISOString(),
    } as never,
    { via: "api" },
  );
  const today = await bot("today", { chat: mia });
  expect(today.data).toMatchObject({
    timeZone: "Europe/Berlin",
    tasks: [
      {
        key: "HOUSE-1",
        num: expect.any(Number),
        title: "Call the plumber",
        status: "todo",
        overdue: true,
      },
    ],
    more: 0,
    waiting: 1,
  });
  const cards = await bot("cards", { chat: mia });
  const { id } = asked as { id: string };
  expect(cards.data.requests).toMatchObject([
    { id, question: { question: "Which colour?" } },
  ]);
  expect(
    cards.data.rows.map((row: { requestId: string }) => row.requestId),
  ).toContain(id);

  const press = (name: string, input: object, who = mia) =>
    bot("press", { chat: who, op: name, input });
  // Only the four buttons there are.
  for (const name of ["task.create", "token.create", "line.credential", "me"])
    expect(await press(name, {}), name).toMatchObject(
      refusedWith(422, "input"),
    );
  // Not Leo's card.
  await connect("leo", leosChat);
  expect(
    (await press("request.answer", { id, reply: "Blue" }, chat(leosChat)))
      .status,
  ).toBeGreaterThanOrEqual(403);
  expect(await press("request.answer", { id, reply: "Red" })).toMatchObject({
    status: 200,
    data: { result: { id } },
  });
  expect(await press("request.answer", { id, reply: "Blue" })).toMatchObject(
    refusedWith(409, "settled"),
  );
  expect((await bot("cards", { chat: mia })).data.requests).toEqual([]);
  // History says how it was pressed.
  const events = await database.db
    .select()
    .from(schema.event)
    .where(eq(schema.event.op, "request.answer"));
  expect(events).toHaveLength(1);
  expect(events[0].actorId).toBe(actors.mia.id);
  expect(JSON.stringify(events[0])).toContain("Telegram");
});

it("refuses what is no request of the line, and never logs one", async () => {
  await connect("mia", miasChat);
  await agentStream("desk").then((one) => one.close());
  const mia = chat(miasChat);
  const secretText = "The word is pomegranate";
  const wrong: unknown[] = [
    "{not json",
    {},
    { chat: mia },
    { chat: { kind: "private", id: 700100200 }, ref: "1", text: secretText },
    { chat: mia, ref: "a b", text: secretText },
    { chat: mia, ref: "1", text: "  " },
    { chat: mia, ref: "1", text: "x".repeat(4001) },
    { chat: mia, ref: "1", text: secretText, replyTo: "not-an-id" },
  ];
  for (const body of wrong)
    expect(await bot("send", body)).toMatchObject(refusedWith(422, "input"));
  const form = await request(credential, "send", secretText, {
    headers: {
      authorization: `Bearer ${credential}`,
      "content-type": "text/plain",
    },
  });
  expect(form.status).toBe(422);
  const big = await bot("send", {
    chat: mia,
    ref: "1",
    text: "x".repeat(70_000),
  });
  expect(big.status).toBeGreaterThanOrEqual(413);
  await bot("send", { chat: mia, ref: "2", text: secretText });

  // Broken inside: the log names the kind of error and nothing else.
  const code = await newCode("leo");
  await database.db.execute(sql`alter table relay_message rename to gone`);
  const events: LiveEvent[] = [];
  bus.subscribe((event) => events.push(event));
  const broken = await bot("send", { chat: mia, ref: "3", text: secretText });
  expect(broken).toMatchObject(refusedWith(500, "internal"));
  expect(JSON.stringify(broken)).not.toContain("pomegranate");
  await database.db.execute(sql`alter table gone rename to relay_message`);
  await database.db.execute(sql`alter table ours_telegram_code rename to gone`);
  expect(
    await bot("link", { chat: chat(leosChat), code, name: "Leo" }),
  ).toMatchObject(refusedWith(500, "internal"));
  await database.db.execute(sql`alter table gone rename to ours_telegram_code`);
  expect(logged.length).toBeGreaterThan(0);
  const all = logged.join("\n");
  for (const secret of ["pomegranate", credential, code, miasChat, leosChat])
    expect(all).not.toContain(secret);
});

it("closes both streams at the next heartbeat when a sign-in ends", async () => {
  lineHeartbeat.ms = 40;
  const desk = await agentStream("desk");
  const stream = await listen(credential, "stream");
  await stream.until(() => stream.state.raw.includes(": heartbeat"));
  // Behind the back of the bus.
  await database.db.execute(sql`update ours_line set token_hash = 'aa'`);
  await database.db.execute(sql`delete from api_token`);
  await Promise.all([stream.ended(), desk.ended()]);
  await reload("desk");
});

it("keeps an open stream and its unconfirmed messages through a rename", async () => {
  await connect("mia", miasChat);
  const desk = await agentStream("desk");
  const send = (ref: string, agent: string) =>
    bot("send", { chat: chat(miasChat), ref, text: ref, agent });
  await send("before", "desk");
  await desk.until(() => desk.texts().length === 1);
  await op("mia", "actor.update", {
    handle: "desk",
    newHandle: "robin",
    name: "Robin",
  });
  await desk.until(() =>
    desk.of("ready").some((row) => row.agent.handle === "robin-mia"),
  );
  expect((await send("after", "@desk")).data.agent.handle).toBe("robin-mia");
  await desk.until(() => desk.texts().length === 2);
  expect(desk.texts()).toEqual(["before", "after"]);
  expect((await op("mia", "line.update", { agent: "desk" })).agent).toBe(
    "robin-mia",
  );
  await desk.close();
  const again = await agentStream("desk");
  expect(again.of("ready")[0].agent.handle).toBe("robin-mia");
  await again.until(() => again.texts().length === 2);
  expect(again.texts()).toEqual(["before", "after"]);
  await again.close();
});

it("refreshes an open agent stream when its owner changes handle", async () => {
  await op("mia", "actor.update", { handle: "desk", newHandle: "robin" });
  const desk = await agentStream("desk");
  try {
    expect(desk.of("ready")[0].agent.handle).toBe("robin-mia");
    await op("ada", "actor.update", { handle: "mia", newHandle: "ivy" });
    await desk.until(() => desk.of("ready").length === 2);
    expect(desk.of("ready")[1].agent.handle).toBe("robin-ivy");
  } finally {
    await desk.close();
  }
});

const startedAt = "2026-01-01T09:30:00Z";
const liveDesk = (id = instance) =>
  agentStream("desk", `instance=${id}&take=1&files=1&events=1&threads=1`);
const liveBot = () => listen(credential, "stream?events=1");
const emit = (data: unknown) => post(tokens.desk, "agent/event", data);
const snapshot = (seq: number, ...ids: string[]) => ({
  kind: "state",
  instance,
  seq,
  program: "codex",
  caps: [],
  runs: ids.map((id) => ({ id, startedAt })),
});
const steps = (run: string) => ({
  kind: "steps",
  instance,
  run,
  steps: [
    { name: "Read", text: "token=not-a-real-value", ignored: "hidden" },
    { name: "", text: "working", said: true },
  ],
});
const stop = (linkId: string, run: string) => ({
  kind: "stop",
  chat: miasChat,
  agent: "desk",
  linkId,
  run,
});
const ask = async (ref = "42.2", thread: string | null = "37") =>
  (
    await bot("send", {
      chat: chat(miasChat),
      agent: "desk",
      ref,
      thread,
      text: "Question",
    })
  ).data.id as string;

it("refuses Stop while the listener is still waiting for ready", async () => {
  await connect("mia", miasChat);
  const response = await request(
    tokens.desk,
    `agent/stream?instance=${instance}&files=1&events=1`,
  );
  const feed = lineOpen.agents.get(actors.desk.id)?.feed;
  const event = { kind: "stop", run: crypto.randomUUID() } as const;
  expect(feed?.stop(event)).toBe(false);
  const reader = response.body?.getReader();
  await reader?.read(); // Retry interval.
  const first = await reader?.read();
  expect(new TextDecoder().decode(first?.value)).toMatch(/^event: ready\n/);
  expect(feed?.stop(event)).toBe(true);
  await reader?.cancel();
});

it("scrubs step names and keeps redacted previews within their limits", async () => {
  await connect("mia", miasChat);
  await liveDesk();
  const stream = await liveBot();
  const run = await ask();
  await emit(snapshot(1, run));
  const url = "https://a:b@x ";
  const batch = {
    ...steps(run),
    steps: [
      { name: "token=not-a-real-value", text: url.repeat(8) },
      { name: url.repeat(3), text: "" },
    ],
  };
  expect((await emit(batch)).data).toEqual({ sent: true });
  await stream.until(() => stream.of("steps").length === 1);
  const [first, second] = stream.of("steps")[0].steps;
  expect.soft(first.name).toBe("[redacted]");
  expect.soft(first.text).toBe("https://[redacted]@x ".repeat(8).slice(0, 120));
  expect(second.name).toBe("https://[redacted]@x ".repeat(3).slice(0, 48));
});

it("keeps only current Telegram runs of this agent and replays state after ready", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  await connect("leo", leosChat);
  const desk = await liveDesk();
  const laptop = await agentStream("laptop");
  const scout = await agentStream("scout");
  const run = await ask();
  const others = [
    (await bot("send", { chat: chat(leosChat), ref: "1", text: "Other" })).data
      .id,
    (
      await bot("send", {
        chat: chat(miasChat),
        agent: "laptop",
        ref: "2",
        text: "Other",
      })
    ).data.id,
    crypto.randomUUID(),
  ];
  const { sendRelayMessage, dmChannel } = await import(
    "../../../../packages/core/src/relay"
  );
  const ordinary = await sendRelayMessage(ctx("mia"), {
    channel: dmChannel(actors.mia.id, actors.desk.id),
    body: "From the app",
    metadata: { link: linkId, ref: "55", thread: "71" },
  });
  others.push(ordinary.id);
  const traffic: LiveEvent[] = [];
  const unsubscribe = bus.subscribe((event) => traffic.push(event));
  expect((await emit(snapshot(2, run, ...others, run))).data).toEqual({
    sent: false,
  });
  expect((await emit(snapshot(1))).data).toEqual({ sent: false });
  expect((await emit(steps(run))).data).toEqual({ sent: false });
  const stream = await liveBot();
  await stream.until(() => stream.of("state").length === 1);
  expect(stream.frames.map((frame) => frame.event)).toEqual(["ready", "state"]);
  const destination = {
    chat: chat(miasChat),
    linkId,
    agent: { handle: "desk", name: actors.desk.name },
  };
  expect(stream.of("state")).toEqual([
    {
      ...destination,
      program: "codex",
      caps: [],
      runs: [{ id: run, ref: "42.2", thread: "37", startedAt }],
    },
  ]);
  expect((await emit(snapshot(2))).data).toEqual({ sent: false });
  expect((await emit(steps(others[0]))).data).toEqual({ sent: false });
  expect((await emit(steps(run))).data).toEqual({ sent: true });
  await stream.until(() => stream.of("steps").length === 1);
  expect(stream.of("steps")).toEqual([
    {
      ...destination,
      run,
      steps: [
        { name: "Read", text: "[redacted]" },
        { name: "", text: "working", said: true },
      ],
    },
  ]);
  const command = stop(linkId, run);
  const rejected = [
    ...others.map((id) => ({ run: id })),
    { chat: "700100499" },
    { chat: leosChat },
    { linkId: crypto.randomUUID() },
    { agent: "scout" },
    { agent: "laptop" },
    { agent: "missing" },
  ];
  const unknown = await bot("event", { ...command, run: "guess" });
  expect(unknown).toMatchObject(refusedWith(404, "unknown"));
  for (const change of rejected)
    expect(await bot("event", { ...command, ...change })).toEqual(unknown);
  expect((await bot("event", { ...command, ignored: "hidden" })).data).toEqual({
    sent: true,
  });
  await desk.until(() => desk.of("event").length === 1);
  expect(desk.of("event")).toEqual([{ kind: "stop", run }]);
  expect((await emit(snapshot(3))).data).toEqual({ sent: true });
  expect((await emit(steps(run))).data).toEqual({ sent: false });
  await stream.until(() => stream.of("state").length === 2);
  expect(stream.of("state")[1].runs).toEqual([]);
  expect(stream.of("steps")).toHaveLength(1);
  expect(logged.join("\n")).not.toMatch(/not-a-real-value|working|hidden/);
  expect(traffic).toEqual([]);
  unsubscribe();
  expect(await database.db.select().from(schema.relayMessage)).toHaveLength(4);
  await Promise.all([
    desk.close(),
    laptop.close(),
    scout.close(),
    stream.close(),
  ]);
});

it("drops a replaced listener's requests including one in flight on the same instance", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  const desk = await liveDesk();
  const run = await ask();
  await emit(snapshot(3, run));
  const body = new ReadableStream(
    {
      async pull(controller) {
        await liveDesk();
        controller.enqueue(Buffer.from(JSON.stringify(snapshot(4, run))));
        controller.close();
      },
    },
    { highWaterMark: 0 },
  );
  const delayed = await request(tokens.desk, "agent/event", "", {
    body,
    duplex: "half",
  } as RequestInit);
  expect((await delayed.json()).data).toEqual({ sent: false });
  await desk.ended();
  const stream = await liveBot();
  const next = await liveDesk("replacement");
  expect((await emit(snapshot(5, run))).data).toEqual({ sent: false });
  expect(
    (await emit({ ...snapshot(1, run), instance: "replacement" })).data,
  ).toEqual({ sent: true });
  await stream.until(() => stream.of("state").length === 1);
  expect((await emit(steps(run))).data).toEqual({ sent: false });
  expect(stream.of("steps")).toEqual([]);
  await next.close();
  await stream.close();
  lineOpen.returned.clear();
  lineTiming.startedAt = Date.now();
  const back = await liveBot();
  expect((await bot("event", stop(linkId, run))).data).toEqual({ sent: false });
  const returned = await liveDesk();
  expect((await emit(snapshot(1))).data).toEqual({ sent: true });
  await back.until(() => back.of("state").length > 0);
  expect(back.of("state").map((state) => state.runs)).toEqual([[]]);
  expect(returned.of("event")).toEqual([]);
  await Promise.all([returned.close(), back.close()]);
});

it("never replays an old snapshot or forwards old steps and Stop after relinking", async () => {
  const old = (await connect("mia", miasChat)).settings.linkId;
  const desk = await liveDesk();
  const run = await ask();
  await emit(snapshot(1, run));
  const link = (await connect("mia", miasChat)).settings.linkId;
  expect(link).not.toBe(old);
  const stream = await liveBot();
  expect((await emit(steps(run))).data).toEqual({ sent: false });
  for (const linkId of [old, link])
    expect(await bot("event", stop(linkId, run))).toMatchObject(
      refusedWith(404, "unknown"),
    );
  expect((await emit(snapshot(2, run))).data).toEqual({ sent: true });
  await stream.until(() => stream.of("state").length > 0);
  expect(stream.of("state")).toEqual([
    expect.objectContaining({ linkId: link, runs: [] }),
  ]);
  expect(stream.of("steps")).toEqual([]);
  expect(desk.of("event")).toEqual([]);
  await Promise.all([stream.close(), desk.close()]);
});

it("takes the thread from the original DM even with storage off", async () => {
  vi.stubEnv("ZACK_LINE_FILES", "off");
  lineTiming.awayMs = 60;
  const { linkId } = (await connect("mia", miasChat)).settings;
  const plain = await agentStream("desk", `instance=${instance}&events=1`);
  expect(plain.of("ready")[0]).not.toHaveProperty("linkId");
  expect(plain.of("ready")[0]).not.toHaveProperty("events");
  const desk = await liveDesk();
  const stream = await liveBot();
  for (const side of [desk, stream]) {
    expect(side.of("ready")[0].events).toBe(1);
    expect(side.of("ready")[0]).not.toHaveProperty("files");
  }
  for (const thread of ["0", "01", "12345678901234567890", -1])
    expect(
      await bot("send", { chat: chat(miasChat), ref: "5", text: "x", thread }),
    ).toMatchObject(refusedWith(422, "input"));
  const id = await ask();
  expect(await ask("42.2", "501")).toBe(id);
  await desk.until(() => desk.of("message").length === 1);
  expect(desk.of("message")[0]).toMatchObject({ id, thread: "37", linkId });
  await stream.until(() => stream.of("away").length === 1);
  await post(tokens.desk, "agent/taken", { id });
  await stream.until(() => stream.of("taken").length === 1);
  for (const event of ["taken", "away"])
    expect(stream.of(event)[0]).toMatchObject({ id, thread: "37" });
  await post(tokens.desk, "agent/answer", {
    ref: "1",
    replyTo: id,
    thread: "501",
    text: "Interrupted",
    format: "md",
    resume: true,
  });
  await post(tokens.desk, "agent/answer", {
    ref: "2",
    thread: "501",
    text: "Other",
    resume: false,
  });
  await stream.until(() => stream.texts().length === 2);
  expect(stream.of("message")[0]).toMatchObject({
    thread: "37",
    resume: true,
    format: "md",
  });
  expect(stream.of("message")[1]).not.toHaveProperty("format");
  expect(
    await post(tokens.desk, "agent/answer", {
      ref: "3",
      text: "x",
      format: "html",
    }),
  ).toMatchObject(refusedWith(422, "input"));
  expect(stream.of("message")[1].thread).toBeNull();
  await post(tokens.desk, "agent/answer", {
    ref: `${id}.waiting`,
    replyTo: id,
    text: "Waiting",
  });
  await stream.until(() => stream.texts().length === 3);
  expect(stream.of("message")[2]).toMatchObject({
    thread: "37",
    waiting: true,
  });
  expect(stream.of("message")[1]).not.toHaveProperty("resume");
  const rows = await database.db.select().from(schema.relayMessage);
  expect(rows.find((r) => r.body === "Interrupted")?.metadata).toMatchObject({
    resume: "1",
    format: "md",
  });
  expect(rows.find((r) => r.body === "Question")?.metadata).toMatchObject({
    thread: "37",
  });
});

it("does not announce skipped topics as taken by an older listener", async () => {
  await connect("mia", miasChat);
  const desk = await liveDesk();
  const stream = await liveBot();
  await ask();
  await desk.until(() => desk.texts().length === 1);
  const main = await ask("43", null);
  const older = await agentStream(
    "desk",
    `instance=${instance}&files=1&events=1`,
  );
  await older.until(() => older.of("message").some((m) => m.id === main));
  await post(tokens.desk, "agent/taken", { id: main });
  await stream.until(() => stream.of("taken").some((m) => m.id === main));
  expect(stream.of("taken").map((m) => m.id)).toEqual([main]);
});

it("keeps an unconfirmed topic out of an older listener on replay", async () => {
  await connect("mia", miasChat);
  const desk = await liveDesk();
  const topic = await ask();
  await desk.until(() => desk.texts().length === 1);
  const main = await ask("43", null);
  for (const flags of ["", "&files=1&events=1"]) {
    const older = await agentStream("desk", `instance=${instance}${flags}`);
    await older.until(() => older.of("message").some((m) => m.id === main));
    expect(older.of("message").map((m) => m.id)).toEqual([main]);
  }
  const again = await liveDesk();
  await again.until(() => again.texts().length === 2);
  expect(again.of("message").map((m) => m.id)).toEqual([topic, main]);
});

it.each(["old", "off"])(
  "preserves the exact streams and answer receipt with events %s",
  async (mode) => {
    const off = mode === "off";
    if (off) {
      vi.stubEnv("ZACK_LINE_EVENTS", "off");
      expect(
        (await bot("bot", { username: "example_bot" })).data,
      ).not.toHaveProperty("events");
    }
    const { linkId } = (await connect("mia", miasChat)).settings;
    const desk = off ? await liveDesk() : await agentStream("desk");
    const stream = off ? await liveBot() : await listen(credential, "stream");
    const agent = { handle: "desk", name: actors.desk.name };
    const target = chat(miasChat);
    const id = await ask("42.2", null);
    await desk.until(() => desk.texts().length === 1);
    expect((await emit(snapshot(1, id))).data).toEqual({ sent: false });
    expect((await bot("event", stop(linkId, id))).data).toEqual({
      sent: false,
    });
    await post(tokens.desk, "agent/taken", { id });
    const reply = await request(tokens.desk, "agent/answer", {
      ref: "1",
      replyTo: id,
      text: "Answer",
      resume: true,
      format: "md",
    });
    await stream.until(() => stream.texts().length === 1);
    const [answer] = stream.of("message");
    expect(await reply.text()).toBe(
      JSON.stringify({ ok: true, data: { id: answer.id, linked: true } }),
    );
    const frame = (event: string, data: unknown, id?: string) =>
      `event: ${event}\n${id ? `id: ${id}\n` : ""}data: ${JSON.stringify(data)}\n\n`;
    const retry = "retry: 3000\n\n";
    expect(desk.state.raw).toBe(
      retry +
        frame("ready", {
          heartbeatMs: 20000,
          ...(off && { files: 1, linkId }),
          agent: { ...agent, ...(off && { id: actors.desk.id }) },
          person: {
            ...(off && { id: actors.mia.id }),
            handle: "mia",
            name: actors.mia.name,
            language: "en",
          },
          linked: true,
        }) +
        frame(
          "message",
          {
            id,
            text: "Question",
            at: desk.of("message")[0].at,
            from: "telegram",
            ...(off && { linkId }),
            replyTo: null,
          },
          id,
        ),
    );
    expect(stream.state.raw).toBe(
      retry +
        frame("ready", { heartbeatMs: 20000, chats: [target] }) +
        frame("taken", { chat: target, id, ref: "42.2", agent }) +
        frame(
          "message",
          {
            chat: target,
            id: answer.id,
            agent,
            several: false,
            text: "Answer",
            at: answer.at,
            replyTo: { id, ref: "42.2" },
          },
          answer.id,
        ),
    );
  },
);

it("limits event bodies, steps and snapshots, and rejects the eleventh event per second", async () => {
  await connect("mia", miasChat);
  await liveDesk();
  const base = snapshot(1, crypto.randomUUID());
  const batch = steps(base.runs[0].id);
  for (const bad of [
    { ...base, kind: "private word" },
    { ...base, seq: 0 },
    { ...base, seq: 1.5 },
    { ...base, program: "a".repeat(25) },
    { ...base, caps: Array(17).fill("a") },
    { ...base, caps: [""] },
    { ...base, runs: Array(9).fill(base.runs[0]) },
    { ...base, runs: [{ id: "x", startedAt: "never" }] },
    { ...batch, steps: [] },
    { ...batch, steps: Array(9).fill(batch.steps[0]) },
    { ...batch, steps: [{ name: "", text: "private word" }] },
    { ...batch, steps: [{ name: "a", text: "", said: true }] },
    { ...batch, steps: [{ name: "a".repeat(49), text: "" }] },
    { ...batch, steps: [{ name: "a", text: "a".repeat(121) }] },
    { ...base, ignored: "x".repeat(16384) },
  ]) {
    const reply = await emit(bad);
    expect(reply).toMatchObject(refusedWith(422, "input"));
    expect(JSON.stringify(reply)).not.toContain("private word");
  }
  expect(await bot("event", { kind: "unknown" })).toMatchObject(
    refusedWith(422, "input"),
  );
  vi.useFakeTimers({ toFake: ["Date"] });
  try {
    for (let i = 1; i <= 10; i++)
      expect((await emit(snapshot(i))).status).toBe(200);
    expect(await emit(batch)).toMatchObject(refusedWith(409, "slow_down"));
    vi.setSystemTime(Date.now() + 1000);
    expect((await emit(batch)).status).toBe(200);
  } finally {
    vi.useRealTimers();
  }
});

it("drops steps for a stalled reader and offers only the latest snapshot on reconnect", async () => {
  await connect("mia", miasChat);
  await liveDesk();
  const run = await ask("4", null);
  const old = await listen(credential, "stream");
  expect((await emit(snapshot(1, run))).data).toEqual({ sent: false });
  const stalled = await request(credential, "stream?events=1");
  await old.ended();
  expect(old.of("state")).toEqual([]);
  await vi.waitFor(() => expect(lineOpen.bot?.forward).toBeDefined());
  expect((await emit(steps(run))).data).toEqual({ sent: false });
  expect((await emit(snapshot(2))).data).toEqual({ sent: true });
  await stalled.body?.cancel();
  const back = await liveBot();
  await back.until(() => back.of("state").length > 0);
  expect(back.of("state").map((state) => state.runs)).toEqual([[]]);
  expect(back.of("steps")).toEqual([]);
});

it("shows only additions of the same person, link, agent and thread", async () => {
  await connect("mia", miasChat);
  await liveDesk();
  const previous = await ask("401");
  await connect("mia", miasChat);
  await connect("leo", leosChat);
  await agentStream("laptop");
  await agentStream("scout");
  const run = await ask("402");
  const first = await ask("403");
  const second = await ask("404");
  const main = await ask("405", null);
  const other = await ask("406", "371");
  const foreign = (
    await bot("send", {
      chat: chat(leosChat),
      ref: "407",
      text: "Other",
      thread: "37",
    })
  ).data.id;
  const differentAgent = (
    await bot("send", {
      chat: chat(miasChat),
      agent: "laptop",
      ref: "408",
      text: "Other",
      thread: "37",
    })
  ).data.id;
  const { sendRelayMessage, dmChannel } = await import(
    "../../../../packages/core/src/relay"
  );
  const ordinary = await sendRelayMessage(ctx("mia"), {
    channel: dmChannel(actors.mia.id, actors.desk.id),
    body: "Only in the app",
    metadata: { thread: "37" },
  });
  const state = (taken: unknown) => ({
    ...snapshot(1),
    caps: ["threads", "follow_ups"],
    program: "claude",
    runs: [
      { id: run, startedAt, taken },
      { id: main, startedAt, taken: [first, other] },
    ],
  });
  for (const wrong of [first, ["guess"], Array(33).fill(first)])
    expect(await emit(state(wrong))).toMatchObject(refusedWith(422, "input"));
  expect(
    (
      await emit(
        state([
          run,
          previous,
          first.toUpperCase(),
          main,
          other,
          first,
          crypto.randomUUID(),
          foreign,
          differentAgent,
          ordinary.id,
          second,
        ]),
      )
    ).data,
  ).toEqual({ sent: false });
  const stream = await liveBot();
  await stream.until(() => stream.of("state").length === 1);
  expect(stream.of("state")[0]).toMatchObject({
    caps: ["threads", "follow_ups"],
    runs: [
      { id: run, thread: "37", taken: [first, second] },
      { id: main, thread: null, taken: [] },
    ],
  });
  expect(stream.state.raw).not.toContain("Only in the app");
});

it.each(["answer", "files/text"])(
  "replays a private question over %s with text for old bots",
  async (route) => {
    vi.stubEnv("ZACK_LINE_FILES", "off");
    const { linkId } = (await connect("mia", miasChat)).settings;
    const desk = await liveDesk();
    expect(desk.of("ready")[0]).toMatchObject({ question: 1, used: 1 });
    const id = await ask();
    const pushed = await watchPush();
    const prompt = "private-choice".repeat(50);
    const question = {
      header: "Day",
      prompt,
      options: [{ label: "Early", description: "At dawn" }, { label: "Late" }],
      multiple: true,
    };
    const text = `${prompt}\n1. Early\n2. Late`;
    const used = {
      in: 4,
      cached: 5,
      out: 6,
      usd: 0.02,
      ms: 112,
      model: "sample-model",
    };
    const input = { linkId, replyTo: id, ref: `${id}.1`, text, question, used };
    const send = (value: unknown) => post(tokens.desk, `agent/${route}`, value);
    for (const bad of [
      null,
      [],
      { ...question, [prompt]: true },
      { ...question, options: [{ label: "x" }, { label: "x" }] },
    ]) {
      const refused = await send({ ...input, question: bad });
      expect(refused).toMatchObject(refusedWith(422, "input"));
      expect(JSON.stringify(refused)).not.toContain("private-choice");
    }
    const events: LiveEvent[] = [];
    bus.subscribe((e) => events.push(e));
    const sent = await send(input);
    expect(sent.status).toBe(200);
    expect(sent.data.at).toEqual(expect.any(String));
    expect(await send({ ...input, text: "changed" })).toEqual(sent);
    const old = await listen(credential, "stream");
    await old.until(() => old.texts().length === 1);
    expect(old.texts()).toEqual([text]);
    expect(old.of("message")[0]).not.toHaveProperty("question");
    expect(old.of("message")[0]).not.toHaveProperty("used");
    await old.close();
    const stream = await liveBot();
    await stream.until(() => stream.texts().length === 1);
    expect(stream.of("message")[0]).toMatchObject({
      question,
      used,
      text,
      thread: "37",
      replyTo: { id },
      id: sent.data.id,
      at: sent.data.at,
    });
    const pick = {
      chat: chat(miasChat),
      replyTo: sent.data.id,
      thread: "37",
      ref: "pick.41",
      text: "Early, Late",
    };
    const chosen = await bot("send", pick);
    expect((await bot("send", { ...pick, text: "Late" })).data.id).toBe(
      chosen.data.id,
    );
    await desk.until(() => desk.texts().length === 2);
    expect(desk.of("message")[1]).toMatchObject({
      text: pick.text,
      pick: true,
      thread: "37",
      replyTo: { id: sent.data.id, text },
    });
    const { readRelayMessage } = await import(
      "../../../../packages/core/src/relay"
    );
    const replyTo = chosen.data.id;
    const reply = await post(tokens.desk, "agent/files/text", {
      linkId,
      replyTo,
      ref: `${replyTo}.1`,
      text: "After the tap",
      used,
    });
    for (const [key, body] of [
      [sent.data.id, text],
      [chosen.data.id, pick.text],
      [reply.data.id, "After the tap"],
    ]) {
      for (const [who, actor] of Object.entries(actors)) {
        const row = await readRelayMessage(ctx(who), actor.id, key);
        if (who === "mia" || who === "desk") {
          expect(row?.body).toBe(body);
          expect(row?.metadata).not.toHaveProperty("_line");
          expect(JSON.stringify(row)).not.toMatch(/At dawn|sample-model/);
        } else expect(row).toBeNull();
      }
    }
    expect(pushed).not.toHaveBeenCalled();
    const signals = await database.db.select().from(schema.agentSignal);
    expect(signals.length).toBeGreaterThan(0);
    expect(JSON.stringify(signals)).not.toMatch(
      /private-choice|Early, Late|After the tap/,
    );
    await database.db.execute(
      sql`update relay_message set created_at = created_at - interval '3 days'`,
    );
    expect((await send(input)).data.id).toBe(sent.data.id);
    expect((await bot("send", pick)).data.id).toBe(chosen.data.id);
    expect(JSON.stringify([logged, events])).not.toMatch(
      /private-choice|Early, Late|After the tap|sample-model/,
    );
  },
);

it("checks picks, replays choices and keeps usage off generic messages", async () => {
  await connect("mia", miasChat);
  const desk = await liveDesk();
  const pick = { model: "claude-sample[1m]", effort: "high" };
  const choices = {
    ...pick,
    models: [{ value: "sample.v2", label: "Sample" }],
    efforts: ["high", "low"],
  };
  for (const bad of [
    { ...choices, models: Array(13).fill(choices.models[0]) },
    { ...choices, efforts: Array(9).fill("low") },
    { ...choices, models: [{ value: "a", label: "x".repeat(41) }] },
    { ...choices, efforts: [""] },
  ])
    expect(await emit({ ...snapshot(1), choices: bad })).toMatchObject(
      refusedWith(422, "input"),
    );
  expect((await emit({ ...snapshot(1), choices })).status).toBe(200);
  const stream = await liveBot();
  await stream.until(() => stream.of("state").length === 1);
  expect(stream.of("state")[0]).toMatchObject({ choices });
  const sent = { chat: chat(miasChat), ref: "41", text: "First", ...pick };
  for (const bad of [
    { model: "--flag" },
    { model: "x".repeat(65) },
    { effort: "x".repeat(17) },
    { model: "x y" },
    { effort: "a=b" },
  ])
    expect(await bot("send", { ...sent, ...bad })).toMatchObject(
      refusedWith(422, "input"),
    );
  const { id } = (await bot("send", sent)).data;
  await desk.until(() => desk.texts().length === 1);
  expect(desk.of("message")[0]).toMatchObject(pick);
  const answer = { ref: `${id}.1`, replyTo: id, text: "Reply" };
  const send = (used: unknown) =>
    post(tokens.desk, "agent/answer", { ...answer, used });
  for (const used of [
    {},
    { ms: -1 },
    { ms: 2, in: 1.5 },
    { ms: 0, usd: -1 },
    { ms: 1, model: "private word" },
  ]) {
    const reply = await send(used);
    expect(reply).toMatchObject(refusedWith(422, "input"));
    expect(JSON.stringify(reply)).not.toContain("private word");
  }
  const used = { model: "reported-model", ms: 5, usd: 1.2 };
  const receipt = await send(used);
  expect(await send({ ms: 1 })).toEqual(receipt);
  await stream.until(() => stream.texts().length === 1);
  expect(stream.of("message")[0]).toMatchObject({ used, text: "Reply" });
  const { readRelayMessage } = await import(
    "../../../../packages/core/src/relay"
  );
  const row = await readRelayMessage(
    ctx("mia"),
    actors.mia.id,
    receipt.data.id,
  );
  expect(row?.body).toBe("Reply");
  expect(JSON.stringify([row, logged])).not.toContain("reported-model");
});

const historyAsk = (linkId: string) => ({
  kind: "ask",
  ask: crypto.randomUUID(),
  chat: miasChat,
  linkId,
  agent: "desk",
  what: "history",
  thread: "37",
  session: crypto.randomUUID(),
  count: 30,
});
const liveSessions = () =>
  emit({ ...snapshot(1), caps: ["sessions", "folders"] });
const historyReply = (ask: string) => ({
  kind: "reply",
  instance,
  ask,
  ok: true,
  data: { messages: [{ from: "person", text: "Private sample".repeat(1500) }] },
});

it("delivers one private session reply to the asking stream only", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  const desk = await liveDesk();
  const stream = await liveBot();
  const request = historyAsk(linkId);
  expect((await bot("event", request)).data).toEqual({ sent: false });
  await liveSessions();
  const traffic: LiveEvent[] = [];
  const unsubscribe = bus.subscribe((event) => traffic.push(event));
  for (const change of [
    { agent: "scout" },
    { chat: leosChat },
    { linkId: "wrong" },
  ])
    expect(await bot("event", { ...request, ...change })).toMatchObject(
      refusedWith(404, "unknown"),
    );
  for (const change of [
    { count: 31 },
    { session: "../bad" },
    { ask: "bad" },
    { thread: "0" },
    { what: "folder", name: "../bad" },
    { what: "rename", title: " ".repeat(100) },
  ])
    expect(await bot("event", { ...request, ...change })).toMatchObject(
      refusedWith(422, "input"),
    );
  for (let i = 0; i < 2; i++)
    expect((await bot("event", request)).data).toEqual({ sent: true });
  await desk.until(() => desk.of("event").length === 1);
  const { ask, what, thread, count, session } = request;
  expect(desk.of("event")).toEqual([
    { kind: "ask", ask, what, thread, count, session },
  ]);
  const reply = historyReply(ask);
  expect(
    await emit({ ...reply, data: { message: "Private sample" } }),
  ).toMatchObject(refusedWith(422, "input"));
  expect(await emit({ ...reply, extra: "x".repeat(65536) })).toMatchObject(
    refusedWith(422, "input"),
  );
  expect((await post(tokens.laptop, "agent/event", reply)).data).toEqual({
    sent: false,
  });
  expect((await emit(reply)).data).toEqual({ sent: true });
  expect((await emit(reply)).data).toEqual({ sent: false });
  await stream.until(() => stream.of("reply").length === 1);
  expect(stream.of("reply")).toEqual([
    {
      chat: chat(miasChat),
      linkId,
      agent: stream.of("state")[0].agent,
      ask,
      ok: true,
      data: reply.data,
    },
  ]);
  expect(traffic).toEqual([]);
  unsubscribe();
  expect(JSON.stringify(logged)).not.toContain("Private sample");
  const replacement = await liveBot();
  await replacement.until(() => replacement.of("state").length === 1);
  expect(replacement.of("reply")).toEqual([]);
});

it("asks for project folders only a listener that offers them", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  const desk = await liveDesk();
  const stream = await liveBot();
  await liveSessions();
  const ref = crypto.randomUUID();
  const common = { kind: "ask", chat: miasChat, linkId, agent: "desk" };
  const asks = [
    { what: "projects", page: 0, parent: ref },
    { what: "bind", thread: "37", ref },
    { what: "project", thread: "37", ref },
  ].map((row) => ({ ...common, ask: crypto.randomUUID(), ...row }));
  for (const request of asks)
    expect((await bot("event", request)).data).toEqual({ sent: false });
  await emit({ ...snapshot(2), caps: ["sessions", "folders", "projects"] });
  for (const change of [{ ref: "/private/path" }, { thread: undefined }])
    expect(await bot("event", { ...asks[1], ...change })).toMatchObject(
      refusedWith(422, "input"),
    );
  for (const request of asks)
    expect((await bot("event", request)).data).toEqual({ sent: true });
  await desk.until(() => desk.of("event").length === 3);
  const reply = (index: number, more: object) =>
    emit({ kind: "reply", instance, ask: asks[index].ask, ...more });
  const project = { name: "Private folder", ref };
  // A full path is not a name.
  expect(
    await reply(1, { ok: true, data: { ...project, name: "/private/path" } }),
  ).toMatchObject(refusedWith(422, "input"));
  const kept = { ok: true, data: { ...project, kept: true } };
  expect((await reply(2, kept)).data).toEqual({ sent: true });
  const lost = { ok: false, reason: "folder" };
  expect((await reply(1, lost)).data).toEqual({ sent: true });
  await stream.until(() => stream.of("reply").length === 2);
  expect(stream.of("reply")).toMatchObject([kept, lost]);
  expect(JSON.stringify(logged)).not.toContain("Private folder");
});

it("drops session replies on replacement, disconnect or relink", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  const desk = await liveDesk();
  await liveSessions();
  const query = async () => {
    const item = historyAsk(linkId);
    expect((await bot("event", item)).data).toEqual({ sent: true });
    return historyReply(item.ask);
  };
  const stream = await liveBot();
  const a = await query();
  const next = await liveBot();
  await stream.ended();
  expect((await emit(a)).data).toEqual({ sent: false });
  const b = await query();
  await liveDesk();
  await desk.ended();
  await liveSessions();
  expect((await emit(b)).data).toEqual({ sent: false });
  const c = await query();
  await connect("mia", miasChat);
  expect((await emit(c)).data).toEqual({ sent: false });
  expect(next.of("reply")).toEqual([]);
  await next.close();
  expect((await emit(c)).data).toEqual({ sent: false });
});

it("limits concurrent session asks and expires them after thirty seconds", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  await liveDesk();
  const stream = await liveBot();
  await liveSessions();
  vi.useFakeTimers({ toFake: ["Date"] });
  try {
    const first = historyAsk(linkId);
    for (let i = 0; i < 32; i++)
      expect((await bot("event", i ? historyAsk(linkId) : first)).data).toEqual(
        { sent: true },
      );
    expect(await bot("event", historyAsk(linkId))).toMatchObject(
      refusedWith(409, "slow_down"),
    );
    vi.setSystemTime(Date.now() + 30_001);
    expect((await emit(historyReply(first.ask))).data).toEqual({ sent: false });
    const item = historyAsk(linkId);
    expect((await bot("event", item)).data).toEqual({ sent: true });
    expect(
      (
        await emit({
          kind: "reply",
          instance,
          ask: item.ask,
          ok: false,
          reason: "gone",
        })
      ).data,
    ).toEqual({ sent: true });
    expect(stream.of("reply")[0]).toMatchObject({
      ask: item.ask,
      ok: false,
      reason: "gone",
    });
  } finally {
    vi.useRealTimers();
  }
});

it("shows command output in the DM, including replies from an older server", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  await liveDesk();
  const replyTo = await ask();
  const pushed = await watchPush();
  const text = "Usage for this session";
  const used = { ms: 5, model: "sample-model" };
  const sent = await post(tokens.desk, "agent/files/text", {
    linkId,
    replyTo,
    ref: `${replyTo}.1`,
    text,
    used,
  });
  const { readRelayMessage } = await import(
    "../../../../packages/core/src/relay"
  );
  const read = () => readRelayMessage(ctx("mia"), actors.mia.id, sent.data.id);
  expect((await read())?.body).toBe(text);
  await database.db
    .update(schema.relayMessage)
    .set({
      body: "?",
      metadata: { via: "line", _line: JSON.stringify({ text, used }) },
    })
    .where(eq(schema.relayMessage.id, sent.data.id));
  const old = await read();
  expect(pushed).not.toHaveBeenCalled();
  expect(old?.body).toBe(text);
  expect(old?.metadata).not.toHaveProperty("_line");
});

it("negotiates live text at both ends, limits it by run and never replays it", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  const flags = `instance=${instance}&take=1&files=1&events=1&threads=1&live=1`;
  const desk = await agentStream("desk", flags);
  await liveBot();
  const plain = await ask("1");
  await desk.until(() => desk.of("message").length === 1);
  expect(desk.of("message")[0].live).toBeUndefined();
  await emit(snapshot(1, plain));
  const sendLive = (run: string, text = "draft") =>
    emit({ kind: "live", instance, run, text });
  expect((await sendLive(plain)).data.sent).toBe(false);
  const stream = await listen(credential, "stream?events=1&live=1");
  expect(stream.of("ready")[0].live).toBe(1);
  const run = await ask("2");
  await desk.until(() => desk.of("message").length === 2);
  expect(desk.of("message")[1].live).toBe(true);
  expect((await sendLive(run)).data.sent).toBe(false);
  await emit(snapshot(2, run));
  expect((await sendLive(run, "token=abcdefghijk, token=abc")).data.sent).toBe(
    true,
  );
  expect((await sendLive(run)).data.sent).toBe(false);
  await stream.until(() => stream.of("live").length === 1);
  expect(stream.of("live")[0]).toEqual({
    chat: chat(miasChat),
    linkId,
    agent: { handle: "desk", name: actors.desk.name },
    run,
    text: "[redacted] ",
  });
  const again = await listen(credential, "stream?events=1&live=1");
  await again.until(() => again.of("state").length === 1);
  expect(again.of("live")).toHaveLength(0);
  await liveDesk();
  await emit(snapshot(1, run));
  expect((await sendLive(run)).data.sent).toBe(false);
});

it("only projects verified topic excerpts to a listener that asked", async () => {
  await connect("mia", miasChat);
  const flags = `instance=${instance}&take=1&files=1&events=1&threads=1&prompts=1`;
  const desk = await agentStream("desk", flags);
  const source = await ask("20");
  const { data: answer } = await post(tokens.desk, "agent/answer", {
    replyTo: source,
    ref: "reply",
    text: "Read a book today.",
  });
  const send = (ref: string, more: object) =>
    bot("send", {
      chat: chat(miasChat),
      agent: "desk",
      text: "Why?",
      thread: "37",
      excerpt: "a book",
      ref,
      ...more,
    });
  await send("21", { replyTo: answer.id });
  const stream = await listen(credential, "stream?events=1&prompts=1");
  expect(stream.of("ready")[0].prompts).toBe(1);
  await send("22", { replyTo: answer.id });
  await send("23", { replyTo: answer.id, thread: "38" });
  await send("24", { excerptRef: "20", excerpt: "Question" });
  await send("25", { excerptRef: "99" });
  await desk.until(() => desk.of("message").length === 6);
  expect(desk.of("message").map((m) => m.excerpt)).toEqual([
    undefined,
    undefined,
    "a book",
    undefined,
    "Question",
    undefined,
  ]);
  const old = await liveDesk();
  await old.until(() => old.of("message").length === 6);
  expect(old.of("message").every((m) => !("excerpt" in m))).toBe(true);
});

it("only marks directly typed personal commands with both streams opted in", async () => {
  await connect("mia", miasChat);
  const desk = await agentStream(
    "desk",
    `instance=${instance}&take=1&files=1&events=1&threads=1&prompts=1`,
  );
  const send = (ref: string, more: object = {}) =>
    bot("send", {
      chat: chat(miasChat),
      agent: "desk",
      ref,
      text: "/review",
      ownCommand: true,
      ...more,
    });
  const source = await send("1");
  await listen(credential, "stream?events=1&prompts=1");
  await send("2");
  await send("3", { replyTo: source.data.id });
  await send("pick.4");
  await send("5", { excerpt: "quote" });
  await send("6", { text: "Forwarded message:\n/review" });
  await desk.until(() => desk.of("message").length === 6);
  expect(desk.of("message").map((m) => !!m.ownCommand)).toEqual([
    false,
    true,
    false,
    false,
    false,
    false,
  ]);
  const old = await liveDesk();
  await old.until(() => old.of("message").length === 6);
  expect(old.of("message").every((m) => !m.ownCommand)).toBe(true);
});

const waitingCall = (run: string, more: object = {}) => ({
  id: crypto.randomUUID(),
  run,
  tool: "Bash",
  text: "make sample",
  folder: "Sample",
  until: "2026-01-01T09:35:00Z",
  ...more,
});
const approvalDesk = (id = instance) =>
  agentStream(
    "desk",
    `instance=${id}&take=1&files=1&events=1&threads=1&approvals=1`,
  );
const approvalBot = () => listen(credential, "stream?events=1&approvals=1");

it("shows waiting calls only to a bot that asked, again after its restart, and stores none", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  expect((await liveDesk()).of("ready")[0].approvals).toBeUndefined();
  const desk = await approvalDesk();
  expect(desk.of("ready")[0].approvals).toBe(1);
  const run = await ask();
  await desk.until(() => desk.of("message").length === 1);
  const secret = "not-a-real-value";
  const call = waitingCall(run, { text: `make\ntoken=${secret}` });
  const foreign = waitingCall(crypto.randomUUID());
  const waiting = { ...snapshot(1, run), approvals: [call, foreign] };
  // No bot yet: the call may wait for it.
  expect((await emit(waiting)).data).toEqual({ sent: false });
  const old = await liveBot();
  await old.until(() => old.of("state").length === 1);
  expect(old.of("ready")[0].approvals).toBeUndefined();
  expect(old.of("state")[0].approvals).toBeUndefined();
  expect((await emit({ ...waiting, seq: 2 })).data).toEqual({
    sent: true,
    approvals: false,
  });
  expect(old.of("state").at(-1).approvals).toBeUndefined();
  for (let i = 0; i < 2; i++) {
    const stream = await approvalBot();
    expect(stream.of("ready")[0].approvals).toBe(1);
    await stream.until(() => stream.of("state").length === 1);
    expect(stream.of("state")[0]).toMatchObject({
      chat: chat(miasChat),
      linkId,
      agent: { handle: "desk" },
      runs: [{ id: run, thread: "37" }],
    });
    expect(stream.of("state")[0].approvals).toEqual([
      { ...call, text: "make\n[redacted]", partial: true },
    ]);
  }
  // Eight long previews fit, and a wrong shape does not.
  const long = "\u20ac".repeat(1000);
  expect(
    (
      await emit({
        ...snapshot(3, run),
        approvals: Array.from({ length: 8 }, () =>
          waitingCall(run, { text: long }),
        ),
      })
    ).data,
  ).toEqual({ sent: true });
  for (const bad of [{ text: `${long}1` }, { folder: "" }, { id: "1" }])
    expect(
      await emit({ ...snapshot(4, run), approvals: [waitingCall(run, bad)] }),
    ).toMatchObject(refusedWith(422, "input"));
  const rows = await database.db.select().from(schema.relayMessage);
  expect(JSON.stringify(rows) + logged.join("\n")).not.toMatch(
    /make|not-a-real-value/,
  );
});

it("takes one answer for a waiting call, from its own chat, link and agent", async () => {
  const { linkId } = (await connect("mia", miasChat)).settings;
  const other = (await connect("leo", leosChat)).settings.linkId;
  const desk = await approvalDesk();
  const stream = await approvalBot();
  const run = await ask();
  await desk.until(() => desk.of("message").length === 1);
  const [call, second] = [waitingCall(run), waitingCall(run)];
  await emit({ ...snapshot(1, run), approvals: [call, second] });
  const reply = {
    kind: "approve",
    chat: miasChat,
    agent: "desk",
    linkId,
    id: call.id,
    answer: "allow",
  };
  for (const wrong of [
    { chat: leosChat },
    { chat: leosChat, linkId: other },
    { linkId: other },
    { agent: "scout" },
    { chat: "700100999" },
  ])
    expect(await bot("event", { ...reply, ...wrong })).toMatchObject(
      refusedWith(404, "unknown"),
    );
  for (const wrong of [{ agent: "laptop" }, { id: crypto.randomUUID() }])
    expect((await bot("event", { ...reply, ...wrong })).data).toEqual({
      sent: false,
    });
  expect(await bot("event", { ...reply, answer: true })).toMatchObject(
    refusedWith(422, "input"),
  );
  await quiet();
  expect(desk.of("event")).toEqual([]);

  // Two quick taps: the first counts, and its repeat gets the same receipt.
  const deny = { ...reply, answer: "deny" };
  const taps = await Promise.all([bot("event", reply), bot("event", deny)]);
  const sent = taps.map(({ data }) => data.sent);
  expect(sent.filter(Boolean)).toHaveLength(1);
  const [first, late] = sent[0] ? [reply, deny] : [deny, reply];
  expect((await bot("event", first)).data).toEqual({ sent: true });
  expect((await bot("event", late)).data).toEqual({ sent: false });
  await quiet();
  expect(desk.of("event")).toEqual([
    { kind: "approve", id: call.id, answer: first.answer },
  ]);

  // Nobody is asked again, by a new bot or by a state from before the answer.
  const again = await approvalBot();
  await again.until(() => again.of("state").length === 1);
  expect(again.of("state")[0].approvals).toEqual([second]);
  await emit({ ...snapshot(2, run), approvals: [call, second] });
  await again.until(() => again.of("state").length === 2);
  expect(again.of("state")[1].approvals).toEqual([second]);
  // The receipt of the tap was lost, and the call is over by now.
  await emit({ ...snapshot(3, run), approvals: [second] });
  expect((await bot("event", first)).data).toEqual({ sent: true });
  expect((await bot("event", late)).data).toEqual({ sent: false });

  // The answer was lost with the listener's stream: the call waits again.
  const back = await approvalDesk();
  await emit({ ...snapshot(1, run), approvals: [call] });
  await again.until(() => again.of("state").length === 4);
  expect(again.of("state")[3].approvals).toEqual([call]);
  expect((await bot("event", deny)).data).toEqual({ sent: true });
  await back.until(() => back.of("event").length === 1);

  // Nothing goes to a listener whose person has another link by now.
  await emit({ ...snapshot(2, run), approvals: [second] });
  await connect("mia", miasChat);
  expect(
    await bot("event", { ...reply, id: second.id, answer: "allow" }),
  ).toMatchObject(refusedWith(404, "unknown"));
  await quiet();
  expect(back.of("event")).toHaveLength(1);
  await stream.close();
});
