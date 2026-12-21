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
import { createRelayHandler } from "./relay.server";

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
    expect(jp.frames.find((f) => f.id === toJp.id)?.data).toMatchObject({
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
    expect(resumed).toContain(`id: ${second.id}`);
    expect(resumed).not.toContain(`id: ${first.id}`);
  });
});
