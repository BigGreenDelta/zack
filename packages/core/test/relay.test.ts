import { and, eq, like, sql } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import type { LiveEvent } from "../src/contract.ts";
import * as schema from "../src/db/schema.ts";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import { EventBus } from "../src/events.ts";
import type { Actor, OpContext } from "../src/ops/define.ts";
import { callOp } from "../src/ops/index.ts";
import { provisionActor } from "../src/ops/people.ts";
import {
  canSeeChannel,
  dmChannel,
  listRelayChannels,
  listRelayMessages,
  listRelayUnread,
  markRelayRead,
  parseChannel,
  readRelayMessage,
  relayBacklog,
  relayTail,
  scrubSecrets,
  sendRelayMessage,
} from "../src/relay.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let leo: Actor;
let jp: Actor;
let mia: Actor;
let scout: Actor;
let builder: Actor;
const bus = new EventBus();
const events: LiveEvent[] = [];
const send = vi.fn(async (..._args: unknown[]) => 201);
const jobs: Promise<void>[] = [];
const ctx = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  via: "cli",
  now: new Date(),
  bus,
  push: { publicKey: "test-key", origin: "https://zack.example.test", send },
  background: (job) => jobs.push(job),
});
const agent = async (handle: string, by: Actor) => {
  await callOp(ctx(by), "agent.create", { handle });
  const [row] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, handle));
  return row;
};
const signals = (agentId: string) =>
  database.db
    .select()
    .from(schema.agentSignal)
    .where(eq(schema.agentSignal.agentId, agentId));

beforeAll(async () => {
  database = await createTestDb();
  const users = await database.db
    .insert(schema.user)
    .values([
      { id: "leo", name: "Leo", email: "leo@example.test" },
      { id: "jp", name: "JP", email: "jp@example.test" },
      { id: "mia", name: "Mia", email: "mia@example.test" },
    ])
    .returning();
  leo = await provisionActor(database.db, users[0]);
  jp = await provisionActor(database.db, users[1]);
  mia = await provisionActor(database.db, users[2]);
  await enableTestAreas(database.db);
  scout = await agent("scout", leo);
  builder = await agent("builder", jp);
  await database.db.insert(schema.pushSubscription).values({
    actorId: jp.id,
    endpoint: "https://fcm.googleapis.com/fcm/send/relay-test",
    p256dh: "key",
    auth: "auth",
    device: "Phone",
  });
  bus.subscribe((event) => events.push(event));
});

afterAll(async () => {
  await Promise.all(jobs);
  await database?.close();
});

describe("channels", () => {
  it("reads every target form people and agents type", () => {
    expect(parseChannel("@Leo")).toEqual({ kind: "dm", handle: "leo" });
    expect(parseChannel("Z-12")).toEqual({ kind: "task", num: 12 });
    expect(parseChannel("task:7")).toEqual({ kind: "task", num: 7 });
    expect(parseChannel("#web")).toEqual({ kind: "project", slug: "web" });
    expect(parseChannel("project:web")).toEqual({
      kind: "project",
      slug: "web",
    });
    expect(parseChannel("room:Agents")).toEqual({
      kind: "room",
      slug: "agents",
    });
    expect(parseChannel("team")).toEqual({ kind: "room", slug: "team" });
    expect(() => parseChannel("room:no spaces")).toThrow(/Unknown relay/);
  });

  it("names a DM the same from both sides", () => {
    expect(dmChannel(leo.id, jp.id)).toBe(dmChannel(jp.id, leo.id));
    expect(canSeeChannel(leo.id, dmChannel(leo.id, jp.id))).toBe(true);
    expect(canSeeChannel(mia.id, dmChannel(leo.id, jp.id))).toBe(false);
    expect(canSeeChannel(mia.id, "room:team")).toBe(true);
  });

  it("replaces credentials instead of refusing the message", () => {
    expect(
      scrubSecrets("use zk_abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG"),
    ).toBe("use [redacted]");
    expect(scrubSecrets("password: hunter2hunter2")).toBe("[redacted]");
  });
});

describe("direct messages", () => {
  it("keep a DM between Leo and JP private to them", async () => {
    const sent = await sendRelayMessage(ctx(leo), {
      to: "@jp",
      body: "Kannst du kurz auf Z-1 schauen?",
    });
    expect(sent.channel).toBe(dmChannel(leo.id, jp.id));
    expect(sent.recipient?.handle).toBe("jp");

    const thread = await listRelayMessages(ctx(jp), { with: "@leo" });
    expect(thread.messages.map((m) => m.id)).toEqual([sent.id]);

    // A third person, and an agent, can neither read nor list it.
    for (const outsider of [mia, scout]) {
      await expect(
        listRelayMessages(ctx(outsider), { channel: sent.channel }),
      ).rejects.toMatchObject({ code: "forbidden" });
      expect(await readRelayMessage(ctx(outsider), outsider.id, sent.id)).toBe(
        null,
      );
      const { channels } = await listRelayChannels(ctx(outsider));
      expect(channels.map((c) => c.channel)).not.toContain(sent.channel);
      const backlog = await relayBacklog(ctx(outsider), {
        since: new Date(0).toISOString(),
      });
      expect(backlog.map((m) => m.id)).not.toContain(sent.id);
      await expect(
        sendRelayMessage(ctx(outsider), {
          channel: sent.channel,
          body: "mitlesen",
        }),
      ).rejects.toMatchObject({ code: "forbidden" });
    }

    const { channels, actors } = await listRelayChannels(ctx(jp));
    // Writing is being seen; who never did anything stays unknown.
    expect(actors.find((a) => a.id === leo.id)?.lastSeenAt).toBe(
      new Date(sent.createdAt).toISOString(),
    );
    expect(actors.find((a) => a.id === scout.id)?.lastSeenAt).toBeNull();
    const dm = channels.find((c) => c.channel === sent.channel);
    expect(dm?.with?.handle).toBe("leo");
    expect(dm?.latest?.body).toBe("Kannst du kurz auf Z-1 schauen?");
  });

  it("pushes a DM to the human recipient, never to the sender", async () => {
    send.mockClear();
    await sendRelayMessage(ctx(leo), { to: "jp", body: "Ping" });
    await Promise.all(jobs);
    expect(send).toHaveBeenCalledTimes(1);
    const [subscription, payload] = send.mock.calls[0] as [
      typeof schema.pushSubscription.$inferSelect,
      string,
    ];
    expect(subscription.actorId).toBe(jp.id);
    const notification = JSON.parse(payload).notification;
    expect(notification.title).toBe("@leo");
    expect(notification.body).toBe("Ping");
    expect(notification.navigate).toContain("#chat=dm%3A");

    send.mockClear();
    await sendRelayMessage(ctx(jp), { to: "leo", body: "Pong" });
    await Promise.all(jobs);
    // Leo has no device: nothing to send, and JP never hears his own message.
    expect(send).not.toHaveBeenCalled();
  });

  it("refuses writing to yourself and to unknown handles", async () => {
    await expect(
      sendRelayMessage(ctx(leo), { to: "@leo", body: "hi" }),
    ).rejects.toMatchObject({ code: "validation" });
    await expect(
      sendRelayMessage(ctx(leo), { to: "@nobody", body: "hi" }),
    ).rejects.toMatchObject({ code: "not_found" });
    await expect(
      sendRelayMessage(ctx(leo), { to: "@jp", body: "x".repeat(4001) }),
    ).rejects.toMatchObject({ code: "validation" });
  });
});

describe("unread", () => {
  const unreadOf = async (actor: Actor) =>
    Object.fromEntries(
      (await listRelayUnread(ctx(actor))).map((c) => [c.channel, c.count]),
    );

  it("marks what is addressed to a person until they open it, without push", async () => {
    const dm = dmChannel(leo.id, mia.id);
    const first = await sendRelayMessage(ctx(leo), { to: "mia", body: "Eins" });
    const second = await sendRelayMessage(ctx(leo), {
      to: "mia",
      body: "Zwei",
    });
    events.length = 0;
    const called = await sendRelayMessage(ctx(leo), {
      channel: "room:umzug",
      body: "@mia @scout wer hat den Schlüssel?",
    });
    // A room nobody is named in stays quiet, for everyone.
    await sendRelayMessage(ctx(leo), {
      channel: "room:leise",
      body: "Nur so.",
    });
    expect(await unreadOf(mia)).toEqual({ [dm]: 2, "room:umzug": 1 });
    expect(events.map((e) => e.audience)).toEqual([[mia.id], []]);
    const { channels } = await listRelayChannels(ctx(mia));
    expect(channels.find((c) => c.channel === dm)?.unread).toBe(2);
    expect(channels.find((c) => c.channel === "room:umzug")?.unread).toBe(1);
    expect(channels.find((c) => c.channel === "room:leise")).not.toHaveProperty(
      "unread",
    );
    // An agent hears through its signals, as before, and carries no mark.
    expect(await unreadOf(scout)).toEqual({});

    // Only the second was in view: the first, further up, stays.
    events.length = 0;
    await markRelayRead(ctx(mia), [second.id]);
    expect((await listRelayMessages(ctx(mia), { with: "leo" })).unread).toEqual(
      [first.id],
    );
    expect(await unreadOf(mia)).toEqual({ [dm]: 1, "room:umzug": 1 });
    // Her other devices hear it. Leo must not learn that she read.
    expect(events).toHaveLength(1);
    expect(events[0]).toMatchObject({ audience: [mia.id], op: "relay.read" });
    await markRelayRead(ctx(mia), [first.id, called.id]);
    expect(await unreadOf(mia)).toEqual({});
    // Nothing left to read: no event, so no device refetches for nothing.
    events.length = 0;
    await markRelayRead(ctx(mia), [second.id]);
    expect(events).toEqual([]);
  });

  it("keeps a person's marks from everyone else", async () => {
    const sent = await sendRelayMessage(ctx(leo), {
      to: "mia",
      body: "Nur für dich",
    });
    for (const other of [leo, jp, scout, builder]) {
      expect(await unreadOf(other)).not.toHaveProperty(sent.channel);
      const { channels } = await listRelayChannels(ctx(other));
      const row = channels.find((c) => c.channel === sent.channel);
      expect(row?.unread).toBeUndefined();
      // Nobody reads on her behalf, the sender included.
      expect(await markRelayRead(ctx(other), [sent.id])).toEqual({ read: 0 });
    }
    const thread = await listRelayMessages(ctx(leo), { with: "mia" });
    expect(thread).not.toHaveProperty("unread");
    expect(await unreadOf(mia)).toEqual({ [sent.channel]: 1 });
    await markRelayRead(ctx(mia), [sent.id]);
  });

  it("counts only conversations that can be opened, and a renamed project keeps its own", async () => {
    const { num } = await callOp(ctx(leo), "task.create", {
      title: "Plakat drucken",
      assignee: "leo",
    });
    await sendRelayMessage(ctx(leo), { to: `Z-${num}`, body: "@mia Farbe?" });
    await callOp(ctx(leo), "project.create", { slug: "alt", name: "Umbau" });
    await sendRelayMessage(ctx(leo), {
      channel: "project:alt",
      body: "@mia Maße?",
    });
    const task = `task:${num}`;
    expect(await unreadOf(mia)).toEqual({ [task]: 1, "project:alt": 1 });

    await callOp(ctx(leo), "task.status", { id: num, status: "trash" });
    await callOp(ctx(leo), "project.update", { slug: "alt", newSlug: "neu" });
    expect(await unreadOf(mia)).toEqual({ "project:neu": 1 });
    // Everything counted opens.
    const { messages, unread } = await listRelayMessages(ctx(mia), {
      channel: "project:neu",
    });
    expect(messages.map((m) => m.id)).toEqual(unread);

    await callOp(ctx(leo), "task.restore", { id: num });
    expect(await unreadOf(mia)).toEqual({ [task]: 1, "project:neu": 1 });
    await database.db
      .delete(schema.relayUnread)
      .where(eq(schema.relayUnread.actorId, mia.id));
  });

  it("lists an unread conversation behind a hundred newer ones", async () => {
    const old = await sendRelayMessage(ctx(leo), {
      channel: "room:vergraben",
      body: "@mia noch offen?",
    });
    await database.db.insert(schema.relayMessage).values(
      Array.from({ length: 101 }, (_, i) => ({
        channel: `room:neu-${i}`,
        senderId: jp.id,
        body: "neu",
      })),
    );
    const buried = async () =>
      (await listRelayChannels(ctx(mia))).channels.filter(
        (c) => c.channel === old.channel,
      );
    expect(await buried()).toMatchObject([{ unread: 1 }]);
    await markRelayRead(ctx(mia), [old.id]);
    expect(await buried()).toEqual([]);
    await database.db
      .delete(schema.relayMessage)
      .where(like(schema.relayMessage.channel, "room:neu-%"));
  });
});

describe("agent to agent", () => {
  it("wakes the receiving agent and publishes one live event", async () => {
    events.length = 0;
    const before = (await signals(builder.id)).length;
    // Two connections, two machines: scout (Leo's) writes to builder (JP's).
    const sent = await sendRelayMessage(
      { ...ctx(scout), connectionId: undefined },
      {
        to: "@builder",
        body: "Build is green on my side, your turn.",
        metadata: { machine: "leo-mac", harness: "claude", bogus: 5 },
      },
    );
    expect(sent.metadata).toEqual({
      machine: "leo-mac",
      harness: "claude",
      via: "cli",
    });
    expect(events).toEqual([
      {
        entity: "relay",
        id: sent.id,
        op: "relay.message",
        actorId: scout.id,
        audience: [...[scout.id, builder.id].sort()],
      },
    ]);
    const woke = await signals(builder.id);
    expect(woke.length).toBe(before + 1);
    expect(woke.at(-1)).toMatchObject({
      kind: "chat",
      actorId: scout.id,
    });
    expect(woke.at(-1)?.message).toContain("@scout wrote you directly");

    // builder answers from its own connection and scout wakes in turn.
    const answer = await sendRelayMessage(ctx(builder), {
      to: "@scout",
      body: "Merging now.",
      replyToId: sent.id,
    });
    expect(answer.replyToId).toBe(sent.id);
    expect((await signals(scout.id)).at(-1)?.kind).toBe("chat");
    const thread = await listRelayMessages(ctx(scout), { with: "builder" });
    expect(thread.messages.map((m) => m.body)).toEqual([
      "Build is green on my side, your turn.",
      "Merging now.",
    ]);
  });

  it("wakes agents mentioned in a room, not those mentioned in a DM", async () => {
    const before = (await signals(scout.id)).length;
    const room = await sendRelayMessage(ctx(jp), {
      channel: "room:agents",
      body: "@scout bitte die Release-Notes prüfen",
    });
    expect(room.channel).toBe("room:agents");
    const after = await signals(scout.id);
    expect(after.length).toBe(before + 1);
    expect(after.at(-1)?.kind).toBe("mention");

    await sendRelayMessage(ctx(jp), {
      to: "@leo",
      body: "@scout soll das nicht sehen",
    });
    expect((await signals(scout.id)).length).toBe(before + 1);
  });

  it("treats a trailing hyphen as punctuation only for unclaimed names", async () => {
    const channel = "room:punctuation";
    const short = await agent("pip", leo);
    const start = await sendRelayMessage(ctx(jp), { channel, body: "Hi" });
    const post = () =>
      sendRelayMessage(ctx(jp), { channel, body: "@pip- please" });
    await post();
    expect(await signals(short.id)).toHaveLength(1);
    const read = () => relayBacklog(ctx(short), { since: start.id, channel });
    expect((await read())[0].mentionFallbacks).toEqual(["pip-"]);
    const exact = await agent("pip-", leo);
    await post();
    expect(await signals(short.id)).toHaveLength(1);
    expect(await signals(exact.id)).toHaveLength(1);
    expect((await read())[1].mentionFallbacks).toBeUndefined();
    await callOp(ctx(leo), "actor.update", {
      handle: "pip-",
      newHandle: "peep",
    });
    await post();
    expect(await signals(exact.id)).toHaveLength(2);
    expect(await signals(short.id)).toHaveLength(1);
  });

  it("links a task and keeps an agent loop from running away", async () => {
    const created = await callOp(ctx(leo), "task.create", {
      title: "Relay testen",
    });
    const num = (created as { num: number }).num;
    const message = await sendRelayMessage(ctx(scout), {
      task: `Z-${num}`,
      body: "Ich übernehme.",
    });
    expect(message.channel).toBe(`task:${num}`);
    expect(message.task).toBe(num);
    const [row] = await database.db
      .select()
      .from(schema.relayMessage)
      .where(
        and(
          eq(schema.relayMessage.id, message.id),
          eq(schema.relayMessage.channel, `task:${num}`),
        ),
      );
    expect(row.taskId).not.toBeNull();

    const loud = await agent("loud", leo);
    for (let i = 0; i < 30; i += 1)
      await sendRelayMessage(ctx(loud), {
        channel: "room:noise",
        body: `${i}`,
      });
    await expect(
      sendRelayMessage(ctx(loud), { channel: "room:noise", body: "again" }),
    ).rejects.toMatchObject({ code: "conflict" });
  });
});

describe("Sol-Loop round 1 regressions", () => {
  it("sends `to: Z-12` to the task's thread, not a DM to @z-12 (S7)", async () => {
    const created = (await callOp(ctx(leo), "task.create", {
      title: "Relay Ziel",
    })) as { num: number };
    const byRef = await sendRelayMessage(ctx(jp), {
      to: `Z-${created.num}`,
      body: "Zum Task",
    });
    expect(byRef.channel).toBe(`task:${created.num}`);
    expect(byRef.recipient).toBeNull();
    expect(byRef.task).toBe(created.num);
    const byPrefix = await sendRelayMessage(ctx(jp), {
      to: `task:${created.num}`,
      body: "Auch zum Task",
    });
    expect(byPrefix.channel).toBe(`task:${created.num}`);
    // A plain handle still means a DM, and #project / room: stay channels.
    expect(
      (await sendRelayMessage(ctx(jp), { to: "mia", body: "DM" })).channel,
    ).toBe(dmChannel(jp.id, mia.id));
    expect(
      (await sendRelayMessage(ctx(jp), { to: "room:ideas", body: "Raum" }))
        .channel,
    ).toBe("room:ideas");
  });

  it("pages back from an ISO `before` without a uuid comparison (S8)", async () => {
    const first = await sendRelayMessage(ctx(mia), {
      channel: "room:history",
      body: "alt",
    });
    await new Promise((resolve) => setTimeout(resolve, 5));
    const cut = new Date().toISOString();
    await new Promise((resolve) => setTimeout(resolve, 5));
    await sendRelayMessage(ctx(mia), {
      channel: "room:history",
      body: "neu",
    });
    const page = await listRelayMessages(ctx(leo), {
      channel: "room:history",
      before: cut,
    });
    expect(page.messages.map((m) => m.id)).toEqual([first.id]);
    // A message id as cursor still tie-breaks on the id.
    const byId = await listRelayMessages(ctx(leo), {
      channel: "room:history",
      before: first.id,
    });
    expect(byId.messages).toEqual([]);
  });

  it("lets concurrent sends of one sender pass the rate limit only up to it (S10)", async () => {
    const burst = await agent("burst", leo);
    const results = await Promise.allSettled(
      Array.from({ length: 40 }, (_, i) =>
        sendRelayMessage(ctx(burst), { channel: "room:burst", body: `${i}` }),
      ),
    );
    const sent = results.filter((r) => r.status === "fulfilled");
    const refused = results.filter((r) => r.status === "rejected");
    expect(sent.length).toBe(30);
    expect(refused.length).toBe(10);
    for (const r of refused)
      expect((r as PromiseRejectedResult).reason).toMatchObject({
        code: "conflict",
      });
    const [{ count }] = await database.db
      .select({ count: sql<number>`count(*)::int` })
      .from(schema.relayMessage)
      .where(eq(schema.relayMessage.senderId, burst.id));
    expect(count).toBe(30);
  });

  it("counts just the sender's last minute across rooms and DMs", async () => {
    const sender = await agent("mixed", leo);
    const channel = "room:mixed";
    await database.db.insert(schema.relayMessage).values([
      ...Array.from({ length: 29 }, (_, i) => ({
        senderId: sender.id,
        channel: i % 2 ? channel : dmChannel(sender.id, leo.id),
        recipientId: i % 2 ? null : leo.id,
        body: "recent",
      })),
      {
        senderId: sender.id,
        channel,
        body: "old",
        createdAt: sql`clock_timestamp() - interval '2 minutes'`,
      },
      { senderId: mia.id, channel, body: "another sender" },
    ]);
    await expect(
      sendRelayMessage(ctx(sender), { to: "mia", body: "last" }),
    ).resolves.toMatchObject({ body: "last" });
    await expect(
      sendRelayMessage(ctx(sender), { channel, body: "over" }),
    ).rejects.toMatchObject({ code: "conflict" });
  });

  it("filters a backlog by sender in the query", async () => {
    const since = new Date(Date.now() - 1000).toISOString();
    const fromMia = await sendRelayMessage(ctx(mia), {
      channel: "room:filter",
      body: "von Mia",
    });
    await sendRelayMessage(ctx(jp), { channel: "room:filter", body: "von JP" });
    const backlog = await relayBacklog(ctx(leo), {
      since,
      channel: "room:filter",
      senderId: mia.id,
    });
    expect(backlog.map((m) => m.id)).toEqual([fromMia.id]);
  });
});

it("keeps the next commit after the last cursor even when the database clock moved back", async () => {
  const channel = "room:clock";
  const [previous] = await database.db
    .insert(schema.relayMessage)
    .values({
      channel,
      senderId: jp.id,
      body: "before",
      createdAt: sql`clock_timestamp() + interval '1 minute'`,
    })
    .returning();
  const next = await sendRelayMessage(ctx(leo), { channel, body: "after" });
  expect(
    (await relayBacklog(ctx(jp), { channel, since: previous.id })).map(
      (row) => row.id,
    ),
  ).toEqual([next.id]);
});

it("continues from an exact timestamp and id after the cursor disappears", async () => {
  const channel = "room:deleted";
  // Force consecutive sends into the same millisecond even on a slow CI host.
  await database.db.insert(schema.relayMessage).values({
    channel,
    senderId: jp.id,
    body: "before rollback",
    createdAt: sql`date_trunc('second',clock_timestamp()) + interval '2 minutes'`,
  });
  const first = await sendRelayMessage(ctx(jp), { channel, body: "first" });
  const cursor = await relayTail(ctx(leo), first.id);
  expect(await relayBacklog(ctx(leo), { channel, since: first })).toEqual([]);
  await database.db
    .delete(schema.relayMessage)
    .where(eq(schema.relayMessage.id, first.id));
  const next = await sendRelayMessage(ctx(mia), { channel, body: "next" });
  expect(
    (await relayBacklog(ctx(leo), { channel, since: cursor })).map(
      (row) => row.id,
    ),
  ).toEqual([next.id]);
  const since = `${first.createdAt}|${first.id}`;
  expect(
    (await relayBacklog(ctx(leo), { channel, since })).map((row) => row.id),
  ).toEqual([next.id]);
  expect(await relayBacklog(ctx(leo), { channel, since: first.id })).toEqual(
    [],
  );
  expect((await relayTail(ctx(leo), first.id, first.createdAt)).id).toBeNull();
});

it("addresses old mentions and DMs to the renamed agent even at the handle limit", async () => {
  const former = `${"a".repeat(79)}-`;
  const bird = await agent(former, leo);
  await callOp(ctx(leo), "actor.update", { handle: former, newHandle: "bird" });
  const dm = await sendRelayMessage(ctx(jp), {
    to: `@${former}`,
    body: "Hello",
  });
  expect(dm.channel).toBe(dmChannel(jp.id, bird.id));
  await sendRelayMessage(ctx(jp), {
    channel: "room:birds",
    body: `@${former} hello`,
  });
  expect((await signals(bird.id)).map((row) => row.kind)).toEqual([
    "chat",
    "mention",
  ]);
});
