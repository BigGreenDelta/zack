import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  provisionActor,
  schema,
} from "@zack/core";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { eq } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { stream as appStream } from "./http.server";
import { createRelayHandler } from "./relay.server";

const state = vi.hoisted(() => ({ runtime: null as unknown }));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

/**
 * The relay over HTTPS, end to end through the handler: tokens as Bearer,
 * JSON in and out, and the SSE stream each client keeps open outward.
 */

let database: Awaited<ReturnType<typeof createTestDb>>;
const bus = new EventBus();
const pushSend = vi.fn(async (..._args: unknown[]) => 201);
const jobs: Promise<void>[] = [];
const relay = createRelayHandler(async () => ({
  db: database.db,
  bus,
  push: {
    publicKey: "test-key",
    origin: "https://zack.example.test",
    send: pushSend,
  },
  background: (job) => jobs.push(job),
}));
const tokens: Record<string, string> = {};
const actors: Record<string, Actor> = {};
const origin = "https://zack.example.test";

const ctx = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now: new Date(),
});

function call(
  who: string | null,
  path: string,
  init: { body?: unknown; signal?: AbortSignal; headers?: HeadersInit } = {},
) {
  const headers = new Headers(init.headers);
  if (who) headers.set("authorization", `Bearer ${tokens[who]}`);
  if (init.body !== undefined) headers.set("content-type", "application/json");
  return relay(
    new Request(`${origin}/api/v1/relay/${path}`, {
      method: init.body === undefined ? "GET" : "POST",
      headers,
      body: init.body === undefined ? undefined : JSON.stringify(init.body),
      signal: init.signal,
    }),
    path.split("?")[0],
  );
}

async function sendAs(who: string, input: Record<string, unknown>) {
  const response = await call(who, "send", { body: input });
  expect(response.status).toBe(201);
  return (await response.json()).data as { id: string; channel: string };
}

/** Reads SSE frames from an open stream until `done` says enough. */
function listen(who: string, query = "") {
  const controller = new AbortController();
  const frames: { event: string; id?: string; data: unknown }[] = [];
  const opened = call(who, `stream${query}`, { signal: controller.signal });
  let buffer = "";
  const pump = (async () => {
    const response = await opened;
    expect(response.headers.get("content-type")).toMatch(/text\/event-stream/);
    const reader = response.body?.getReader();
    if (!reader) return;
    const decoder = new TextDecoder();
    for (;;) {
      const { done, value } = await reader.read().catch(() => ({
        done: true as const,
        value: undefined,
      }));
      if (done) return;
      buffer += decoder.decode(value, { stream: true });
      let end = buffer.indexOf("\n\n");
      while (end >= 0) {
        const frame = buffer.slice(0, end);
        buffer = buffer.slice(end + 2);
        end = buffer.indexOf("\n\n");
        const fields = Object.fromEntries(
          frame
            .split("\n")
            .filter((line) => line && !line.startsWith(":"))
            .map((line) => {
              const at = line.indexOf(":");
              return [line.slice(0, at), line.slice(at + 1).trimStart()];
            }),
        );
        if (fields.data)
          frames.push({
            event: fields.event ?? "message",
            id: fields.id,
            data: JSON.parse(fields.data),
          });
      }
    }
  })();
  return {
    frames,
    messages: () =>
      frames
        .filter((f) => f.event === "message")
        .map((f) => f.data as { id: string; body: string; channel: string }),
    async until(check: () => boolean, ms = 3000) {
      const end = Date.now() + ms;
      while (!check() && Date.now() < end)
        await new Promise((resolve) => setTimeout(resolve, 10));
      expect(check()).toBe(true);
    },
    async close() {
      controller.abort();
      await pump;
    },
  };
}

beforeAll(async () => {
  database = await createTestDb();
  const users = await database.db
    .insert(schema.user)
    .values(
      ["leo", "jp", "mia"].map((id) => ({
        id,
        name: id.toUpperCase(),
        email: `${id}@example.test`,
      })),
    )
    .returning();
  for (const user of users)
    actors[user.id] = await provisionActor(database.db, user);
  await enableTestAreas(database.db);
  for (const [handle, owner] of [
    ["scout", "leo"],
    ["builder", "jp"],
  ] as const) {
    await callOp(ctx(actors[owner]), "agent.create", { handle });
    const [row] = await database.db
      .select()
      .from(schema.actor)
      .where(eq(schema.actor.handle, handle));
    actors[handle] = row;
  }
  for (const [handle, owner] of [
    ["leo", "leo"],
    ["jp", "jp"],
    ["mia", "mia"],
    ["scout", "leo"],
    ["builder", "jp"],
  ] as const) {
    const minted = (await callOp(ctx(actors[owner]), "token.create", {
      name: `relay ${handle}`,
      actor: handle,
    })) as { token: string };
    tokens[handle] = minted.token;
  }
  await database.db.insert(schema.pushSubscription).values({
    actorId: actors.jp.id,
    endpoint: "https://fcm.googleapis.com/fcm/send/relay-web-test",
    p256dh: "key",
    auth: "auth",
    device: "Phone",
  });
});

afterAll(async () => {
  await Promise.all(jobs);
  await database?.close();
});

describe("authentication", () => {
  it("answers 401 without a credential or with a wrong one", async () => {
    for (const path of ["channels", "messages?channel=room:team", "stream"]) {
      const response = await call(null, path);
      expect(response.status).toBe(401);
      expect(response.headers.get("www-authenticate")).toMatch(/^Bearer/);
    }
    const sent = await call(null, "send", { body: { to: "@jp", body: "hi" } });
    expect(sent.status).toBe(401);
    const forged = await relay(
      new Request(`${origin}/api/v1/relay/channels`, {
        headers: {
          authorization: `Bearer zk_${"A".repeat(43)}`,
        },
      }),
      "channels",
    );
    expect(forged.status).toBe(401);
  });

  it("answers 404 for an unknown endpoint", async () => {
    expect((await call("leo", "nope")).status).toBe(404);
  });
});

describe("direct messages over HTTPS", () => {
  it("never shows Leo and JP's DM to a third person", async () => {
    const dm = await sendAs("leo", { to: "@jp", body: "Nur für dich" });
    const mine = await call("jp", "messages?with=@leo");
    expect(mine.status).toBe(200);
    expect(
      (await mine.json()).data.messages.map((m: { id: string }) => m.id),
    ).toContain(dm.id);

    const peek = await call(
      "mia",
      `messages?channel=${encodeURIComponent(dm.channel)}`,
    );
    expect(peek.status).toBe(403);
    const channels = await (await call("mia", "channels")).json();
    expect(
      channels.data.channels.map((c: { channel: string }) => c.channel),
    ).not.toContain(dm.channel);
    const sneak = await call(
      "mia",
      `stream?channel=${encodeURIComponent(dm.channel)}`,
    );
    expect(sneak.status).toBe(403);
  });

  it("pushes to the human recipient", async () => {
    pushSend.mockClear();
    await sendAs("leo", { to: "jp", body: "Bist du da?" });
    await Promise.all(jobs);
    expect(pushSend).toHaveBeenCalledTimes(1);
    const payload = JSON.parse(pushSend.mock.calls[0][1] as string);
    expect(payload.notification.title).toBe("@leo");
    expect(payload.notification.body).toBe("Bist du da?");
  });

  it("marks a message read on the person's other devices and tells no agent", async () => {
    const { id, channel } = await sendAs("leo", { to: "mia", body: "Da?" });
    const unread = async (who: string) => {
      const { data } = await (await call(who, "unread")).json();
      return data.unread.some(
        (c: { channel: string }) => c.channel === channel,
      );
    };
    expect([await unread("mia"), await unread("leo")]).toEqual([true, false]);

    vi.stubEnv("BETTER_AUTH_URL", origin);
    vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret");
    state.runtime = { db: database.db, bus };
    /** What an app window (`/api/v1/stream`) of this actor hears. */
    const app = async (who: string) => {
      const controller = new AbortController();
      const response = await appStream(
        new Request(`${origin}/api/v1/stream`, {
          headers: { authorization: `Bearer ${tokens[who]}` },
          signal: controller.signal,
        }),
      );
      expect(response.status).toBe(200);
      return async () => {
        controller.abort();
        return response.text();
      };
    };
    // Scout is Leo's agent: it hears of Leo's work, never of his chat.
    const [mia, leo, scout] = await Promise.all(
      ["mia", "leo", "scout"].map(app),
    );
    expect(
      (await call("mia", "read", { body: { messageIds: [id] } })).status,
    ).toBe(200);
    await sendAs("mia", { to: "leo", body: "Ja" });
    const heard = await Promise.all([mia(), leo(), scout()]);
    expect(heard[0]).toContain("relay.read");
    expect(heard[1]).not.toContain("relay.read");
    expect(heard[1]).toContain("relay.message");
    expect(heard[2]).not.toContain("relay");
    expect([await unread("mia"), await unread("leo")]).toEqual([false, true]);
    vi.unstubAllEnvs();
  });

  it("refuses bad input with the error envelope", async () => {
    const empty = await call("leo", "send", { body: { to: "@jp", body: "" } });
    expect(empty.status).toBe(422);
    expect((await empty.json()).ok).toBe(false);
    const nobody = await call("leo", "send", {
      body: { to: "@ghost", body: "hi" },
    });
    expect(nobody.status).toBe(404);
  });
});

describe("the live stream", () => {
  it("delivers what a listener may see and filters other people's DMs", async () => {
    const jp = listen("jp");
    await jp.until(() => jp.frames.some((f) => f.event === "ready"));
    expect(jp.frames[0].data).toMatchObject({ me: { handle: "jp" } });

    const toJp = await sendAs("leo", { to: "@jp", body: "live für jp" });
    const toMia = await sendAs("leo", { to: "@mia", body: "geheim für mia" });
    const room = await sendAs("mia", {
      channel: "room:team",
      body: "Hallo Team",
    });
    await jp.until(() => jp.messages().some((m) => m.id === room.id));
    const ids = jp.messages().map((m) => m.id);
    expect(ids).toContain(toJp.id);
    expect(ids).not.toContain(toMia.id);
    expect(
      jp.frames.find((f) => f.id?.endsWith(`|${toJp.id}`))?.data,
    ).toMatchObject({
      body: "live für jp",
      sender: { handle: "leo" },
    });
    await jp.close();
  });

  it("carries agent to agent messages between two connections and wakes the agent", async () => {
    const scout = listen("scout", "?with=@builder");
    await scout.until(() => scout.frames.some((f) => f.event === "ready"));
    const signalsBefore = await database.db
      .select()
      .from(schema.agentSignal)
      .where(eq(schema.agentSignal.agentId, actors.scout.id));

    const question = await sendAs("builder", {
      to: "@scout",
      body: "Tests grün?",
      metadata: { machine: "vps-1", harness: "codex" },
    });
    await sendAs("leo", { channel: "room:team", body: "nicht im Filter" });
    await scout.until(() => scout.messages().some((m) => m.id === question.id));
    expect(scout.messages().map((m) => m.body)).toEqual(["Tests grün?"]);

    const signals = await database.db
      .select()
      .from(schema.agentSignal)
      .where(eq(schema.agentSignal.agentId, actors.scout.id));
    expect(signals.length).toBe(signalsBefore.length + 1);
    expect(signals.at(-1)).toMatchObject({
      kind: "chat",
      actorId: actors.builder.id,
    });
    await scout.close();
  });

  it("replays what a reconnecting listener missed", async () => {
    const first = await sendAs("leo", { to: "@builder", body: "eins" });
    const second = await sendAs("leo", { to: "@builder", body: "zwei" });
    const resumed = await (async () => {
      const controller = new AbortController();
      const response = await call("builder", "stream?with=@leo", {
        signal: controller.signal,
        headers: { "last-event-id": first.id },
      });
      const reader = response.body?.getReader();
      let text = "";
      const decoder = new TextDecoder();
      while (reader && !text.includes(second.id)) {
        const { value, done } = await reader.read();
        if (done) break;
        text += decoder.decode(value);
      }
      controller.abort();
      return text;
    })();
    expect(resumed).toContain(`|${second.id}`);
    expect(resumed).not.toContain(`|${first.id}`);
  });
});

/** Reads one stream's raw SSE text until `enough` says so or it ends. */
async function readStream(
  response: Response,
  enough: (text: string) => boolean,
  ms = 5000,
) {
  const reader = response.body?.getReader();
  const decoder = new TextDecoder();
  let text = "";
  let ended = false;
  const deadline = Date.now() + ms;
  while (reader && !enough(text) && Date.now() < deadline) {
    const { value, done } = await reader.read();
    if (done) {
      ended = true;
      break;
    }
    text += decoder.decode(value, { stream: true });
  }
  const cursors = [...text.matchAll(/^id: (\S+)$/gm)].map((m) => m[1]);
  return {
    text,
    ended,
    cursors,
    ids: cursors.map((cursor) => cursor.split("|")[1]),
  };
}

/**
 * A db whose relay backlog read answers with a snapshot taken before
 * `after()` runs: what `after` commits lands between the backlog query and
 * whatever the stream does next.
 */
function racyDb(db: typeof database.db, after: () => Promise<void>) {
  let armed = true;
  const wrap = <T extends object>(builder: T): T =>
    new Proxy(builder, {
      get(target, prop) {
        const value = Reflect.get(target, prop, target);
        if (typeof value !== "function") return value;
        if (prop === "then")
          return (
            resolve: (rows: unknown) => unknown,
            reject: (error: unknown) => unknown,
          ) =>
            (target as unknown as Promise<unknown[]>)
              .then(async (rows) => {
                const backlog =
                  Array.isArray(rows) &&
                  rows.length > 0 &&
                  typeof rows[0] === "object" &&
                  rows[0] !== null &&
                  "message" in rows[0];
                if (armed && backlog) {
                  armed = false;
                  await after();
                }
                return rows;
              })
              .then(resolve, reject);
        return (...args: unknown[]) => {
          const out = value.apply(target, args);
          return out && typeof out === "object" && "then" in out
            ? wrap(out)
            : out;
        };
      },
    });
  return new Proxy(db, {
    get(target, prop) {
      const value = Reflect.get(target, prop, target);
      return prop === "select" && typeof value === "function"
        ? (...args: unknown[]) => wrap(value.apply(target, args))
        : value;
    },
  });
}

describe("reconnect backlog (S5)", () => {
  it("delivers a message committed between the backlog read and live delivery", async () => {
    const first = await sendAs("leo", { channel: "room:race", body: "eins" });
    const second = await sendAs("leo", { channel: "room:race", body: "zwei" });
    let third: { id: string } | undefined;
    const racy = createRelayHandler(async () => ({
      db: racyDb(database.db, async () => {
        third = await sendAs("jp", { channel: "room:race", body: "drei" });
      }),
      bus,
    }));
    const controller = new AbortController();
    const response = await racy(
      new Request(`${origin}/api/v1/relay/stream?channel=room:race`, {
        headers: {
          authorization: `Bearer ${tokens.builder}`,
          "last-event-id": first.id,
        },
        signal: controller.signal,
      }),
      "stream",
    );
    expect(response.status).toBe(200);
    expect(third).toBeDefined();
    const { ids } = await readStream(response, (text) =>
      text.includes(`|${third?.id}`),
    );
    controller.abort();
    expect(ids).toEqual([second.id, third?.id]);
  });

  async function bulk(channel: string, count: number) {
    const base = Date.now() - 60_000;
    const rows = await database.db
      .insert(schema.relayMessage)
      .values(
        Array.from({ length: count }, (_, i) => ({
          channel,
          senderId: actors.mia.id,
          body: `#${i}`,
          createdAt: new Date(base + i).toISOString(),
        })),
      )
      .returning({ id: schema.relayMessage.id });
    return {
      since: new Date(base - 1).toISOString(),
      ids: rows.map((r) => r.id),
    };
  }

  function open(query: string, lastEventId?: string) {
    const controller = new AbortController();
    return {
      controller,
      response: call("leo", `stream?${query}`, {
        signal: controller.signal,
        headers: lastEventId ? { "last-event-id": lastEventId } : {},
      }),
    };
  }

  it("replays the entire disconnect gap after the cursor row is deleted", async () => {
    const channel = "room:resume";
    const query = `channel=${channel}`;
    const initial = open(query);
    const response = await initial.response;
    const first = await sendAs("jp", { channel, body: "before" });
    const { cursors } = await readStream(response, (text) =>
      text.includes(first.id),
    );
    initial.controller.abort();
    expect(cursors).toEqual([
      expect.stringMatching(new RegExp(`^.+Z[|]${first.id}$`)),
    ]);
    await database.db
      .delete(schema.relayMessage)
      .where(eq(schema.relayMessage.id, first.id));
    const second = await sendAs("mia", { channel, body: "during" });
    const third = await sendAs("jp", { channel, body: "still away" });
    const resumed = open(query, cursors[0]);
    try {
      const result = await readStream(await resumed.response, (text) =>
        text.includes(third.id),
      );
      expect(result.ids).toEqual([second.id, third.id]);
    } finally {
      resumed.controller.abort();
    }
  });

  it("keeps live and reconnected listeners open after deleting the delivered row", async () => {
    const channel = "room:deleted";
    const query = `channel=${channel}`;
    const live = listen("leo", `?${query}`);
    try {
      await live.until(() => live.frames.some((f) => f.event === "ready"));
      const first = await sendAs("jp", { channel, body: "first" });
      await live.until(() => live.messages().some((m) => m.id === first.id));
      await database.db
        .delete(schema.relayMessage)
        .where(eq(schema.relayMessage.id, first.id));
      const resumed = open(query, first.id);
      try {
        const response = await resumed.response;
        expect(response.status).toBe(200);
        const next = await sendAs("mia", { channel, body: "next" });
        await live.until(() => live.messages().some((m) => m.id === next.id));
        expect(live.messages().map((m) => m.id)).toEqual([first.id, next.id]);
        expect(
          (await readStream(response, (text) => text.includes(next.id))).ids,
        ).toEqual([next.id]);
      } finally {
        resumed.controller.abort();
      }
    } finally {
      await live.close();
    }
  });

  it("replays more than one page of missed messages in order", async () => {
    const { since, ids } = await bulk("room:pages", 250);
    const { controller, response } = open("channel=room:pages", since);
    const got = await readStream(await response, (text) =>
      text.includes(`|${ids.at(-1)}`),
    );
    controller.abort();
    expect(got.ids).toEqual(ids);
  });

  it("resumes a capped replay from Last-Event-ID even with the original since query", async () => {
    const { since, ids } = await bulk("room:flood", 520);
    const query = `channel=room:flood&since=${encodeURIComponent(since)}`;
    const first = open(query);
    const capped = await readStream(await first.response, () => false);
    expect(capped.ended).toBe(true);
    expect(capped.ids).toEqual(ids.slice(0, 500));

    const second = open(query, capped.cursors.at(-1));
    const rest = await readStream(await second.response, (text) =>
      text.includes(`|${ids.at(-1)}`),
    );
    second.controller.abort();
    expect(rest.ids).toEqual(ids.slice(500));
  });
});

it("delivers in commit order when the second publication arrives first and resumes after the first frame", async () => {
  const query = "?channel=room:ordered&from=leo";
  const stream = listen("jp", query);
  try {
    await stream.until(() => stream.frames.some((f) => f.event === "ready"));
    const insert = async (senderId: string, body: string) => {
      const [row] = await database.db
        .insert(schema.relayMessage)
        .values({ channel: "room:ordered", senderId, body })
        .returning();
      return row.id;
    };
    const first = await insert(actors.leo.id, "first");
    await insert(actors.mia.id, "filtered");
    const second = await insert(actors.leo.id, "second");
    const publish = (id: string) =>
      bus.publish([
        {
          entity: "relay",
          id,
          op: "relay.message",
          actorId: actors.leo.id,
          audience: [],
        },
      ]);
    publish(second);
    await stream.until(() => stream.messages().some((m) => m.id === second));
    expect(stream.messages().map((m) => m.id)).toEqual([first, second]);
    const resumed = listen("jp", `${query}&since=${stream.messages()[0].id}`);
    try {
      await resumed.until(() => resumed.messages().length > 0);
      publish(first);
      const third = await insert(actors.leo.id, "third");
      publish(third);
      await resumed.until(() => resumed.messages().some((m) => m.id === third));
      expect(resumed.messages().map((m) => m.id)).toEqual([second, third]);
    } finally {
      await resumed.close();
    }
  } finally {
    await stream.close();
  }
});

it("refreshes the listening agent's room mentions on rename and reuse", async () => {
  const owner = { ...ctx(actors.leo), bus };
  const stream = listen("scout");
  try {
    await stream.until(() => stream.frames.length > 0);
    await callOp(owner, "actor.update", {
      handle: "scout",
      newHandle: "sparrow",
    });
    await stream.until(() => stream.frames.length > 1);
    expect(stream.frames.at(-1)?.data).toMatchObject({
      me: { handle: "sparrow-leo", aliases: ["scout"] },
    });
    await callOp(owner, "agent.create", { handle: "scout" });
    await stream.until(() => stream.frames.length > 2);
    expect(stream.frames.at(-1)?.data).not.toHaveProperty("me.aliases");
  } finally {
    await stream.close();
  }
});

it("refreshes a listening agent without aliases when its owner changes handle", async () => {
  const owner = { ...ctx(actors.leo), bus };
  const agent = await callOp(owner, "agent.create", { handle: "finch-leo" });
  tokens.finch = (
    await callOp(owner, "token.create", { name: "finch", actor: agent.handle })
  ).token;
  const stream = listen("finch");
  try {
    const ready = () => stream.frames.filter((f) => f.event === "ready");
    await stream.until(() => ready().length === 1);
    await callOp(owner, "actor.update", { handle: "leo", newHandle: "liam" });
    await stream.until(() => ready().length === 2);
    expect(ready()[1].data).toMatchObject({ me: { handle: "finch-liam" } });
  } finally {
    await stream.close();
  }
});
