import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Readable } from "node:stream";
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
import { AgentFailed } from "../../../../packages/cli/src/line-agents.ts";
import { runLine } from "../../../../packages/cli/src/line-listener.ts";
import { LineStore } from "../../../../packages/cli/src/line-state.ts";
import { maxFileSize } from "../../../../packages/core/src/file-limit";
import { lineOpen, lineTiming } from "../../../../packages/core/src/line";
import * as storage from "../../../../packages/core/src/line-files";
import { maxIncomingFileSize } from "../../../../packages/core/src/line-files";
import { dmChannel } from "../../../../packages/core/src/relay";
import { chat, doorOf, quiet } from "./line-test";
import * as turns from "./turns";

const state = vi.hoisted(() => ({ runtime: undefined as unknown }));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

let database: Awaited<ReturnType<typeof createTestDb>>;
let bus: EventBus;
let person: Actor;
let credential: string;
let token: string;
let other: string;
let agentId: string;
let linkId: string;
const { line, post, listen, request } = doorOf(() => ({
  db: database.db,
  bus,
}));
const to = chat("712345678");
const instance = "agent/stream?instance=file-test";
const agent = () => listen(token, `${instance}&files=1`);
const bot = () => listen(credential, "stream?files=1");
const ctx = (actor: Actor) => ({
  db: database.db,
  bus,
  actor,
  via: "ui" as const,
  now: new Date(),
});
const connect = async () => {
  const { link } = await callOp(ctx(person), "line.connect", {});
  const code = new URL(link).searchParams.get("start");
  const result = await post(credential, "link", {
    chat: to,
    code,
    name: "Test",
  });
  expect(result.status).toBe(200);
  return result.data.settings;
};
const ref = "a.123";
const turn = () => ({ chat: to, linkId, ref });
const prepare = () =>
  post(credential, "files/prepare", { ...turn(), parts: ["10", "9"] });
const file = { name: "private.pdf", mime: "application/pdf", kind: "document" };
const meta = (part = "9") => ({ ...turn(), agentId, part, ...file });
const answer = (replyTo: string) => ({
  linkId,
  replyTo,
  ref: `${replyTo}.file`,
  ...file,
});
const media = "application/octet-stream";
const encode = (fields: object) =>
  Buffer.from(JSON.stringify(fields)).toString("base64url");
const upload = (
  who: string,
  path: string,
  fields: object,
  body: BodyInit,
  extra: Record<string, string> = {},
  signal?: AbortSignal,
) =>
  request(who, path, "", {
    headers: {
      authorization: `Bearer ${who}`,
      "content-type": media,
      "x-line-meta": encode(fields),
      ...extra,
    },
    body,
    signal,
    duplex: "half",
  } as RequestInit);
const put = (body: BodyInit, extra?: Record<string, string>, part?: string) =>
  upload(credential, "files/put", meta(part), body, extra);
const refusal = async (response: Response, status: number, reason: string) => {
  expect(response.status).toBe(status);
  const result = await response.json();
  expect(result).toMatchObject({ ok: false, error: { reason } });
  expect(JSON.stringify(result)).not.toMatch(
    /private.pdf|private caption|private bytes/,
  );
};
const bytes = async (response: Response, expected: string) => {
  expect(response.status).toBe(200);
  expect(response.headers.get("content-type")).toBe(media);
  expect(response.headers.get("cache-control")).toContain("no-store");
  expect(response.headers.get("content-encoding")).toBeNull();
  expect(response.headers.get("content-length")).toBe(
    String(Buffer.byteLength(expected)),
  );
  expect(await response.text()).toBe(expected);
};

beforeEach(async () => {
  vi.stubEnv("BETTER_AUTH_URL", "https://zack.example.test");
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret-00");
  vi.stubEnv("ZACK_LINE_FILES", undefined);
  lineTiming.startedAt = 0;
  lineOpen.fileClosed.clear();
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
  const owner = await provisionActor(db, users[0]);
  person = await provisionActor(db, users[1]);
  await enableTestAreas(db);
  const create = async (handle: string) => {
    await callOp(ctx(person), "agent.create", { handle });
    return (
      await callOp(ctx(person), "token.create", { actor: handle, name: "Test" })
    ).token;
  };
  token = await create("desk");
  other = await create("phone");
  const [desk] = await db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "desk"));
  agentId = desk.id;
  credential = (await callOp(ctx(owner), "line.credential", {})).secret;
  const intro = await post(credential, "bot", { username: "example_bot" });
  expect(intro.data.files).toBe(1);
  const settings = await connect();
  linkId = settings.linkId;
  expect((await post(credential, "settings", { chat: to })).data).toEqual(
    settings,
  );
  expect(Date.parse(settings.linkedAt)).toBeGreaterThan(0);
}, 60_000);

afterEach(async () => {
  lineOpen.bot?.close();
  for (const stream of lineOpen.agents.values()) stream.close();
  vi.restoreAllMocks();
  vi.unstubAllEnvs();
  await database.close();
});

it("negotiates per connection, preserving identities through renames and refreshing only real link changes", async () => {
  const old = await listen(token, instance);
  expect(old.of("ready")[0]).not.toHaveProperty("files");
  expect(old.of("ready")[0].agent).not.toHaveProperty("id");
  expect(lineOpen.agents.get(agentId)?.files).toBe(false);
  const desk = await agent();
  await old.ended();
  expect(lineOpen.agents.get(agentId)?.files).toBe(true);
  const expected = {
    files: 1,
    linkId,
    person: { id: person.id },
    agent: { id: agentId },
  };
  expect(desk.of("ready")[0]).toMatchObject(expected);
  await post(credential, "settings", { chat: to, set: { from: "07:30" } });
  await callOp(ctx(person), "actor.update", {
    handle: "desk",
    newHandle: "table",
    name: "Table",
  });
  await desk.until(() => desk.of("ready").length >= 2);
  expect(desk.of("ready")[1]).toMatchObject({
    ...expected,
    agent: { id: agentId, handle: "table-member" },
  });
  const replacement = await connect();
  expect(replacement.linkId).not.toBe(linkId);
  await desk.until(() => desk.of("ready").length >= 3);
  expect(desk.of("ready")[2]).toMatchObject({
    ...expected,
    linkId: replacement.linkId,
  });
  await post(credential, "unlink", { chat: to });
  await desk.until(() => desk.of("ready").length >= 4);
  expect(desk.of("ready")[3]).toMatchObject({
    files: 1,
    linked: false,
    linkId: null,
  });
  await desk.close();
  expect(lineOpen.agents.has(agentId)).toBe(false);
  const first = await bot();
  expect(first.of("ready")[0]).toMatchObject({ files: 1, chats: [] });
  expect(lineOpen.bot?.files).toBe(true);
  const second = await listen(credential, "stream");
  await first.ended();
  expect(second.of("ready")[0]).not.toHaveProperty("files");
  expect(lineOpen.bot?.files).toBe(false);
  await second.close();
  expect(lineOpen.bot).toBeUndefined();
});

it("requires the right bearer, write access, a private chat and strict fields", async () => {
  for (const path of ["files/prepare", "files/put", "files/send", "files/get"])
    for (const who of [null, token, "zl_wrong"])
      await refusal(await request(who, path, {}), 401, "credential");
  for (const path of [
    "agent/files/get",
    "agent/files/answer",
    "agent/files/text",
  ])
    for (const who of [null, credential, "zk_wrong"])
      await refusal(await request(who, path, {}), 401, "sign_in");
  await refusal(
    await request(
      token,
      "agent/files/get",
      {},
      {
        headers: {
          authorization: `Bearer ${token}`,
          "x-zack-via": "mcp-readonly",
        },
      },
    ),
    403,
    "read_only",
  );
  const parent = randomUUID();
  await refusal(
    await upload(
      token,
      "agent/files/answer",
      { ...answer(parent), recipient: "private caption" },
      "x",
    ),
    422,
    "input",
  );
  await refusal(
    await request(token, "agent/files/text", {
      linkId,
      replyTo: parent,
      ref: `${parent}.1`,
      text: "x",
      chat: to,
    }),
    422,
    "input",
  );
  for (const fields of [
    { chat: { ...to, kind: "group" } },
    { chat: { ...to, linkId } },
    { "private caption": "x" },
    { parts: ["9", "9"] },
    { parts: [9] },
    { ref: "a.!" },
  ])
    await refusal(
      await request(credential, "files/prepare", {
        ...turn(),
        parts: ["9"],
        ...fields,
      }),
      422,
      "input",
    );
  await refusal(
    await request(credential, "files/prepare", {
      ...turn(),
      parts: Array(11).fill("9"),
    }),
    413,
    "file_size",
  );
  await refusal(
    await request(credential, "files/prepare", " ".repeat(65537)),
    422,
    "input",
  );
  for (const raw of [
    "!",
    `${encode(meta())}=`,
    Buffer.from("{").toString("base64url"),
    "a".repeat(4097),
  ])
    await refusal(
      await put("private bytes", { "x-line-meta": raw }),
      422,
      "input",
    );
  await refusal(
    await put("x", { "content-type": "application/json" }),
    422,
    "input",
  );
  await refusal(await put("x", { "content-encoding": "gzip" }), 422, "input");
});

it("counts bytes with or without a length and cancels a stream at overflow", async () => {
  for (const [data, length] of [
    ["", "0"],
    ["x", "2"],
    ["xx", "1"],
    ["x", String(maxIncomingFileSize + 1)],
  ])
    await refusal(
      await put(data, { "content-length": length }),
      413,
      "file_size",
    );
  await refusal(await put(""), 413, "file_size");
  await refusal(await put("x", { "content-length": "+1" }), 422, "input");
  const parent = randomUUID();
  await refusal(
    await upload(token, "agent/files/answer", answer(parent), "x", {
      "content-length": String(maxFileSize + 1),
    }),
    413,
    "file_size",
  );
  for (const limit of [maxIncomingFileSize, maxFileSize]) {
    const chunk = new Uint8Array(1024 * 1024);
    let received = 0;
    const cancel = vi.fn();
    const data = new ReadableStream(
      {
        pull(controller) {
          received += chunk.length;
          controller.enqueue(chunk);
        },
        cancel,
      },
      { highWaterMark: 0 },
    );
    const result =
      limit === maxFileSize
        ? await upload(token, "agent/files/answer", answer(parent), data)
        : await put(data);
    await refusal(result, 413, "file_size");
    expect(received).toBe(limit + chunk.length);
    expect(cancel).toHaveBeenCalledOnce();
  }
});

it("checks agent and bot credentials again after slow uploads", async () => {
  const slow = (change: () => Promise<unknown>) =>
    new ReadableStream(
      {
        async pull(controller) {
          await change();
          controller.enqueue(new Uint8Array([1]));
          controller.close();
        },
      },
      { highWaterMark: 0 },
    );
  await refusal(
    await upload(
      token,
      "agent/files/answer",
      answer(randomUUID()),
      slow(() => database.db.execute(sql`delete from api_token`)),
    ),
    401,
    "sign_in",
  );
  await refusal(
    await put(slow(() => database.db.execute(sql`delete from ours_line`))),
    401,
    "credential",
  );
});

it("checks revocation while waiting for a download turn", async () => {
  const held = await turns.fileTurn(maxFileSize);
  const entered = vi.spyOn(turns, "fileTurn");
  const result = request(token, "agent/files/get", {
    linkId,
    id: randomUUID(),
    messageId: randomUUID(),
  });
  try {
    await vi.waitFor(() => expect(entered).toHaveBeenCalled());
    await database.db.execute(sql`delete from api_token`);
  } finally {
    held?.[Symbol.dispose]();
  }
  await refusal(await result, 401, "sign_in");
});

it("returns a JSON refusal while a large upload is still arriving", async () => {
  const server = createServer(async (req, res) => {
    const incoming = new Request("http://127.0.0.1/api/v1/line/files/put", {
      method: "POST",
      headers: req.headers,
      body: Readable.toWeb(req) as unknown as ReadableStream,
      duplex: "half",
    } as RequestInit);
    const result = await line(incoming, "files/put");
    res.writeHead(result.status, Object.fromEntries(result.headers));
    res.end(await result.text());
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  try {
    const address = server.address();
    if (!address || typeof address === "string") throw new Error();
    for (const [who, status, reason] of [
      ["zl_wrong", 401, "credential"],
      [credential, 413, "file_size"],
      [credential, 409, "files_off"],
    ] as const) {
      if (status === 409) vi.stubEnv("ZACK_LINE_FILES", "off");
      const result = await fetch(
        `http://127.0.0.1:${address.port}/api/v1/line/files/put`,
        {
          method: "POST",
          headers: {
            authorization: `Bearer ${who}`,
            "content-type": media,
            "x-line-meta": encode(meta()),
          },
          body: new Uint8Array(maxIncomingFileSize + (status === 413 ? 1 : 0)),
        },
      );
      await refusal(result, status, reason);
    }
  } finally {
    server.close();
    server.closeAllConnections();
    await once(server, "close");
  }
});

async function sendAlbum() {
  expect((await prepare()).data).toEqual({ agentId });
  const items = [];
  for (const part of ["10", "9"]) {
    const data = `private bytes ${part}`;
    const response = await put(data, {}, part);
    expect(response.status).toBe(200);
    const { id, size } = (await response.json()).data;
    expect(size).toBe(data.length);
    items.push({
      id,
      part,
      caption: `private caption ${part}`,
      forwarded: part === "9",
    });
  }
  const result = await post(credential, "files/send", {
    ...turn(),
    agentId,
    items,
  });
  expect(result).toMatchObject({
    status: 200,
    data: { parts: ["9", "10"], online: true },
  });
  return {
    messageId: result.data.id as string,
    linkId,
    id: items[1].id as string,
  };
}

it("sends an album and one answer, with downloads restricted to the exact pair and direction", async () => {
  const desk = await agent();
  const stream = await bot();
  const part = "12345678901234567890";
  const route = await post(credential, "files/prepare", {
    ...turn(),
    ref: part,
    parts: [part],
  });
  expect(route.data).toEqual({ agentId });
  const match = await sendAlbum();
  await desk.until(() => desk.texts().length === 1);
  const [message] = desk.of("message");
  expect(message).toMatchObject({
    id: match.messageId,
    linkId,
    from: "telegram",
    expiresAt: expect.any(String),
    files: [
      {
        ...file,
        id: match.id,
        part: "9",
        forwarded: true,
        caption: "private caption 9",
      },
      { ...file, part: "10", forwarded: false, caption: "private caption 10" },
    ],
  });
  expect(message.text).not.toMatch(/private/);
  await bytes(
    await request(token, "agent/files/get", match),
    "private bytes 9",
  );
  await refusal(await request(other, "agent/files/get", match), 404, "unknown");
  await refusal(
    await request(credential, "files/get", { ...match, chat: to }),
    404,
    "unknown",
  );
  for (const field of ["id", "linkId", "messageId"])
    await refusal(
      await request(token, "agent/files/get", {
        ...match,
        [field]: randomUUID(),
      }),
      404,
      "unknown",
    );
  await post(token, "agent/taken", { id: match.messageId });
  const fields = answer(match.messageId);
  await refusal(
    await upload(other, "agent/files/answer", fields, "x"),
    404,
    "unknown",
  );
  const receipt = await upload(
    token,
    "agent/files/answer",
    fields,
    "answer bytes",
  );
  expect(receipt.status).toBe(200);
  const { id } = (await receipt.json()).data;
  await stream.until(() => stream.texts().length === 1);
  const [reply] = stream.of("message");
  expect(reply).toMatchObject({
    chat: to,
    linkId,
    id,
    replyTo: { id: match.messageId, ref: "9" },
    files: [{ ...file, part: "1", caption: "", forwarded: false, size: 12 }],
  });
  const get = { linkId, messageId: id, id: reply.files[0].id };
  await bytes(
    await request(credential, "files/get", { ...get, chat: to }),
    "answer bytes",
  );
  await refusal(await request(token, "agent/files/get", get), 404, "unknown");
  await refusal(
    await request(credential, "files/get", {
      ...get,
      chat: to,
      linkId: randomUUID(),
    }),
    404,
    "unknown",
  );
  await stream.close();
  await desk.close();
  expect((await prepare()).data.id).toBe(match.messageId);
  const retry = await upload(
    token,
    "agent/files/answer",
    fields,
    "answer bytes",
  );
  expect((await retry.json()).data).toEqual({ id, linked: true });
  const replay = await bot();
  await replay.until(() => replay.texts().length === 1);
  expect(replay.of("message")[0]).toEqual(reply);
  await post(credential, "delivered", { chat: to, id });
  const next = await bot();
  await quiet();
  expect(next.texts()).toEqual([]);
});

it("keeps old peers on generic notices and refuses new transfers to an incapable destination", async () => {
  const old = await listen(token, instance);
  expect((await prepare()).error.reason).toBe("files_unavailable");
  await old.close();
  expect((await prepare()).error.reason).toBe("files_unavailable");
  const desk = await agent();
  const match = await sendAlbum();
  await desk.close();
  const replay = await listen(token, instance);
  await replay.until(() => replay.texts().length === 1);
  expect(replay.texts()[0]).toBeTruthy();
  expect(replay.state.raw).not.toMatch(
    /private.pdf|private caption|private bytes|files|linkId/,
  );
  const fields = answer(match.messageId);
  const send = () =>
    upload(token, "agent/files/answer", fields, "private bytes");
  await refusal(await send(), 409, "files_unavailable");
  await listen(credential, "stream");
  await refusal(await send(), 409, "files_unavailable");
  await bot();
  expect((await send()).status).toBe(200);
  const plain = await listen(credential, "stream");
  await plain.until(() => plain.texts().length === 1);
  expect(plain.state.raw).not.toMatch(
    /private.pdf|private caption|private bytes|files|linkId/,
  );
});

it("keeps scoped text available with file storage off and discards it after relinking", async () => {
  const desk = await agent();
  const match = await sendAlbum();
  await desk.close();
  vi.stubEnv("ZACK_LINE_FILES", "off");
  expect(
    (await post(credential, "bot", { username: "example_bot" })).data,
  ).not.toHaveProperty("files");
  const replay = await agent();
  const stream = await bot();
  for (const peer of [replay, stream])
    expect(peer.of("ready")[0]).not.toHaveProperty("files");
  await replay.until(() => replay.texts().length === 1);
  expect(replay.of("message")[0]).toMatchObject({
    files: [],
    fileError: "files_off",
  });
  expect(replay.state.raw).not.toContain("private");
  await refusal(
    await request(token, "agent/files/get", match),
    409,
    "files_off",
  );
  await refusal(await put("x"), 409, "files_off");
  const replyTo = match.messageId;
  const fields = { linkId, replyTo, ref: `${replyTo}.1`, text: "scoped text" };
  expect((await post(token, "agent/files/text", fields)).status).toBe(200);
  await stream.until(() => stream.texts().includes(fields.text));
  expect(stream.of("message")[0].linkId).toBe(linkId);
  await connect();
  await refusal(
    await request(token, "agent/files/text", fields),
    404,
    "unknown",
  );
  vi.stubEnv("ZACK_LINE_FILES", undefined);
  lineTiming.startedAt = 0;
  lineOpen.fileClosed.clear();
  await refusal(await request(token, "agent/files/get", match), 404, "unknown");
  const next = await agent();
  const nextBot = await bot();
  await post(credential, "send", { chat: to, ref: "42", text: "fresh" });
  await next.until(() => next.texts().includes("fresh"));
  expect(next.texts()).toEqual(["fresh"]);
  expect(nextBot.texts()).toEqual([]);
});

it("refuses expired bytes and replays the failure without metadata", async () => {
  const desk = await agent();
  const match = await sendAlbum();
  await desk.close();
  vi.useFakeTimers({ toFake: ["Date"] });
  try {
    vi.setSystemTime(Date.now() + 25 * 3600_000);
    await refusal(
      await request(token, "agent/files/get", match),
      410,
      "file_expired",
    );
    const replay = await agent();
    await replay.until(() => replay.texts().length === 1);
    expect(replay.of("message")[0]).toMatchObject({
      files: [],
      fileError: "file_expired",
    });
    expect(replay.state.raw).not.toContain("private");
  } finally {
    vi.useRealTimers();
  }
});

it("scans past a full page of revoked turns on both streams without acknowledging the next DM", async () => {
  await (await agent()).close();
  const channel = dmChannel(person.id, agentId);
  const stale = randomUUID();
  for (const [senderId, recipientId, via] of [
    [person.id, agentId, "telegram"],
    [agentId, person.id, "line"],
  ]) {
    const pair = { senderId, recipientId, channel };
    const [parent] = await database.db
      .insert(schema.relayMessage)
      .values(
        Array.from({ length: 200 }, () => ({
          ...pair,
          body: "previous link",
          metadata: { via, link: stale },
        })),
      )
      .returning({ id: schema.relayMessage.id });
    // Custom relay marks cannot make a file turn or reveal an old parent.
    await database.db.insert(schema.relayMessage).values({
      ...pair,
      body: "next",
      replyToId: parent.id,
      metadata: { via: "api", link: linkId, files: "1" },
    });
  }
  for (const open of [agent, bot]) {
    for (let attempt = 0; attempt < 2; attempt++) {
      const stream = await open();
      await stream.until(() => stream.texts().length > 0);
      expect(stream.texts()).toEqual(["next"]);
      const [message] = stream.of("message");
      expect(message.replyTo).toBeNull();
      expect(message).not.toHaveProperty("files");
      expect(message).not.toHaveProperty("linkId");
      await stream.close();
    }
  }
});

it.each(["agent/taken", "agent/answer", "agent/event"])(
  "rechecks a revoked listener after reading %s",
  async (path) => {
    const body = new ReadableStream(
      {
        async pull(controller) {
          await database.db.execute(sql`delete from api_token`);
          const input =
            path === "agent/event"
              ? {
                  kind: "state",
                  instance: "file-test",
                  seq: 1,
                  program: "codex",
                  caps: [],
                  runs: [],
                }
              : path === "agent/taken"
                ? { id: randomUUID() }
                : { ref: "1", text: "reply" };
          controller.enqueue(Buffer.from(JSON.stringify(input)));
          controller.close();
        },
      },
      { highWaterMark: 0 },
    );
    await refusal(
      await request(token, path, "", { body, duplex: "half" } as RequestInit),
      401,
      "sign_in",
    );
  },
);

it.each(["restart", "disconnect"])(
  "retries both directions for two minutes after a %s",
  async (cause) => {
    const desk = await agent();
    const stream = await bot();
    const { messageId } = await sendAlbum();
    const send = () =>
      upload(token, "agent/files/answer", answer(messageId), "answer");
    const next = { chat: to, linkId, ref: "24" };
    const stage = await upload(
      credential,
      "files/put",
      { ...next, agentId, part: "24", ...file },
      "next",
    );
    const { id } = (await stage.json()).data;
    const commit = () =>
      post(credential, "files/send", {
        ...next,
        agentId,
        items: [{ id, part: "24", caption: "", forwarded: false }],
      });
    const start = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(start);
    await desk.close();
    await stream.close();
    if (cause === "restart") {
      lineOpen.returned.clear();
      lineOpen.fileClosed.clear();
      lineTiming.startedAt = start;
    }
    clock.mockReturnValue(start + 119_999);
    expect(
      (await post(credential, "files/prepare", { ...next, parts: ["24"] }))
        .error.reason,
    ).toBe("slow_down");
    await refusal(await put("other", {}, "11"), 409, "slow_down");
    expect((await commit()).error.reason).toBe("slow_down");
    await refusal(await send(), 409, "slow_down");
    clock.mockReturnValue(start + 120_000);
    expect((await commit()).error.reason).toBe("files_unavailable");
    await refusal(await send(), 409, "files_unavailable");
    await agent();
    await bot();
    // A returning listener still has to confirm the first album.
    expect((await post(token, "agent/taken", { id: messageId })).status).toBe(
      200,
    );
    const receipt = await commit();
    expect(receipt.status).toBe(200);
    expect((await commit()).data.id).toBe(receipt.data.id);
    const reply = await send();
    expect(reply.status).toBe(200);
    expect((await (await send()).json()).data).toEqual(
      (await reply.json()).data,
    );
  },
);

it("waits while a returning listener confirms an older message", async () => {
  const desk = await agent();
  const { messageId } = await sendAlbum();
  await desk.close();
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 30_000);
  await agent();
  const next = { chat: to, linkId, ref: "25", parts: ["25"] };
  const ask = () => post(credential, "files/prepare", next);
  expect((await ask()).error.reason).toBe("slow_down");
  await post(token, "agent/taken", { id: messageId });
  expect((await ask()).data).toEqual({ agentId });
});

it("accepts overlapping file answers from two threads of one agent", async () => {
  await listen(token, `${instance}&files=1&events=1&threads=1`);
  const stream = await listen(credential, "stream?files=1&events=1");
  const start = async (thread: string) => {
    const { data } = await post(credential, "send", {
      chat: to,
      ref: thread,
      thread,
      text: "Attach",
    });
    const reading = Promise.withResolvers<void>();
    const release = Promise.withResolvers<void>();
    const body = new ReadableStream(
      {
        async pull(controller) {
          reading.resolve();
          await release.promise;
          controller.enqueue(Buffer.from(thread));
          controller.close();
        },
      },
      { highWaterMark: 0 },
    );
    const response = upload(token, "agent/files/answer", answer(data.id), body);
    await Promise.race([reading.promise, response]);
    return { release: release.resolve, response };
  };
  const first = await start("11");
  const second = await start("12");
  first.release();
  second.release();
  expect((await first.response).status).toBe(200);
  expect((await second.response).status).toBe(200);
  await stream.until(() => stream.texts().length === 2);
  expect(
    stream
      .of("message")
      .map((part) => part.thread)
      .sort(),
  ).toEqual(["11", "12"]);
});

it("lets an agent replace its own stalled upload without waiting for a disconnect", async () => {
  await agent();
  const stream = await bot();
  const { messageId } = await sendAlbum();
  const send = (who: string, data: BodyInit) =>
    upload(who, "agent/files/answer", answer(messageId), data);
  const stall = async () => {
    const entered = Promise.withResolvers<void>();
    const cancelled = vi.fn();
    const response = send(
      token,
      new ReadableStream(
        {
          pull() {
            entered.resolve();
          },
          cancel: cancelled,
        },
        { highWaterMark: 0 },
      ),
    );
    await Promise.race([
      entered.promise,
      response.then((r) => {
        throw new Error(`Upload refused before reading: ${r.status}`);
      }),
    ]);
    return { cancelled, response };
  };
  const logged = vi.spyOn(console, "error").mockImplementation(() => {});
  const first = await stall();
  await refusal(await send(other, "other"), 404, "unknown");
  expect(first.cancelled).not.toHaveBeenCalled();
  const second = await stall();
  await refusal(await first.response, 409, "slow_down");
  expect(first.cancelled).toHaveBeenCalledOnce();
  // The first upload's cleanup must leave the second one cancellable.
  const final = await send(token, "replacement");
  expect(final.status).toBe(200);
  await refusal(await second.response, 409, "slow_down");
  expect(second.cancelled).toHaveBeenCalledOnce();
  expect(logged).not.toHaveBeenCalled();
  await stream.until(() => stream.texts().length === 1);
  const [reply] = stream.of("message");
  await bytes(
    await request(credential, "files/get", {
      linkId,
      chat: to,
      messageId: reply.id,
      id: reply.files[0].id,
    }),
    "replacement",
  );
});

it("does not log a client hanging up during an upload as a server fault", async () => {
  const logged = vi.spyOn(console, "error").mockImplementation(() => {});
  const stop = new AbortController();
  const body = new ReadableStream(
    {
      pull() {
        stop.abort();
      },
    },
    { highWaterMark: 0 },
  );
  const response = await upload(
    token,
    "agent/files/answer",
    answer(randomUUID()),
    body,
    {},
    stop.signal,
  );
  expect(stop.signal.aborted).toBe(true);
  expect(response.ok).toBe(false);
  expect(logged).not.toHaveBeenCalled();
});

it.each(["files/get", "agent/files/get"])(
  "skips the database read if %s was cancelled while waiting",
  async (path) => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    const held = await turns.fileTurn(maxFileSize);
    const entered = vi.spyOn(turns, "fileTurn");
    const read = vi.spyOn(storage, "lineFileBytes");
    const stop = new AbortController();
    const fields = { linkId, id: randomUUID(), messageId: randomUUID() };
    const bot = path === "files/get";
    const result = request(
      bot ? credential : token,
      path,
      bot ? { ...fields, chat: to } : fields,
      { signal: stop.signal },
    );
    try {
      await vi.waitFor(() => expect(entered).toHaveBeenCalled());
      stop.abort();
    } finally {
      held?.[Symbol.dispose]();
    }
    expect((await result).ok).toBe(false);
    expect(read).not.toHaveBeenCalled();
    expect(logged).not.toHaveBeenCalled();
  },
);

it("keeps split Markdown, Stop, resume and a file refusal in their threads", async () => {
  const root = await mkdtemp(join(tmpdir(), "line-"));
  const home = join(root, "state");
  const folder = join(root, "work");
  await mkdir(folder);
  const store = await LineStore.open(home);
  const controller = new AbortController();
  const receipt = Promise.withResolvers<void>();
  const log: string[] = [];
  const stream = await listen(credential, "stream?files=1&events=1");
  const ask = async (ref: string, thread: string, text: string) =>
    (await post(credential, "send", { chat: to, ref, thread, text })).data.id;
  const paragraphs = ["**First**", "**Second**", "**Third**"].map(
    (title) => `${title} ${"x".repeat(2500)}`,
  );
  // Hold the first receipt while the other thread stops.
  let hold = true;
  const fileParts: [string | undefined, string][] = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (url, init) => {
    const req = new Request(url, init);
    const path = new URL(req.url).pathname.slice("/api/v1/line/".length);
    if (path.startsWith("agent/files/")) {
      const [part] = store.data.outbox;
      fileParts.push([part.thread, part.ref]);
    }
    const response = await line(req, path);
    if (hold && path === "agent/answer") {
      hold = false;
      await receipt.promise;
    }
    return response;
  });
  const ended = runLine({
    home,
    folder,
    store,
    minutes: 1,
    signal: controller.signal,
    credentials: async () => ({ url: "http://127.0.0.1", token }),
    recheck: async () => false,
    log: (entry) => log.push(entry),
    agent: {
      name: "Stand-in",
      async run({ prompt, session, onSession, onSaid, files, signal }) {
        await onSession(session.id);
        if (prompt.startsWith("Wait")) {
          signal.throwIfAborted();
          onSaid?.("**Partial**");
          return new Promise<string>((_, reject) => {
            signal.addEventListener("abort", () => reject(signal.reason));
          });
        }
        if (prompt.startsWith("Long")) return paragraphs.join("\n");
        if (prompt.startsWith("Pause")) {
          onSaid?.("**Paused**");
          throw new AgentFailed("listener.cutOff");
        }
        if (!files || !session.started) throw new Error("Missing session");
        await writeFile(join(folder, "private.pdf"), "private bytes");
        await writeFile(
          join(folder, files.manifest),
          JSON.stringify({ path: "private.pdf" }),
        );
        return "**Continued**";
      },
    },
  });
  try {
    await stream.until(() => !!store.data.scope);
    const run = await ask("1", "11", "Wait");
    await stream.until(() =>
      stream
        .of("state")
        .some((s) => s.runs.some((r: { id: string }) => r.id === run)),
    );
    const long = await ask("2", "12", "Long");
    await stream.until(() => stream.texts().length === 1);
    expect(store.data.outbox.map((p) => [p.thread, p.ref, p.format])).toEqual(
      [1, 2, 3].map((n) => ["12", `${long}.${n}`, "md"]),
    );
    const stop = await post(credential, "event", {
      kind: "stop",
      chat: to.id,
      agent: "desk",
      linkId,
      run,
    });
    expect(stop.data).toEqual({ sent: true });
    await stream.until(() => stream.texts().length === 3);
    receipt.resolve();
    await stream.until(() => stream.texts().length === 5);
    const messages = () => stream.of("message");
    expect(messages().map((p) => [p.thread, p.format, p.text])).toEqual([
      ["12", "md", paragraphs[0]],
      ["11", "md", "**Partial**"],
      ["11", undefined, expect.stringContaining("Stopped")],
      ["12", "md", paragraphs[1]],
      ["12", "md", paragraphs[2]],
    ]);
    await ask("3", "13", "Pause");
    await stream.until(
      () => stream.texts().length === 7 && !store.data.outbox.length,
    );
    expect(messages()[5]).toMatchObject({
      thread: "13",
      format: "md",
      text: "**Paused**",
    });
    expect(messages().filter((p) => p.resume)).toEqual([messages()[6]]);
    expect(messages()[6].thread).toBe("13");
    expect(messages()[6]).not.toHaveProperty("format");
    const session = store.session("13").id;
    vi.stubEnv("ZACK_LINE_FILES", "off");
    const continued = await ask("4", "13", "continue");
    await stream.until(() => stream.texts().length === 9);
    expect(fileParts).toEqual([
      ["13", `${continued}.1`],
      ["13", `${continued}.file`],
      ["13", `${continued}.2`],
    ]);
    expect(store.session("13").id).toBe(session);
    expect(messages()[7]).toMatchObject({
      thread: "13",
      format: "md",
      text: "**Continued**",
    });
    expect(messages()[8]).toMatchObject({
      thread: "13",
      text: expect.stringContaining("Files are off"),
    });
    expect(messages()[8]).not.toHaveProperty("format");
    expect(log.join() + stream.state.raw).not.toMatch(
      /private bytes|private\.pdf/,
    );
  } finally {
    receipt.resolve();
    controller.abort();
    await ended;
  }
});

it("keeps a file turn in its first thread for progress and both answer routes", async () => {
  const desk = await listen(token, `${instance}&files=1&events=1&threads=1`);
  const stream = await listen(credential, "stream?files=1&events=1");
  const pick = { model: "sample", effort: "high" };
  const fields = { chat: to, linkId, ref: "9", thread: "12", ...pick };
  const route = await post(credential, "files/prepare", {
    ...fields,
    parts: ["9"],
  });
  expect(route.data).toEqual({ agentId });
  const uploaded = await upload(
    credential,
    "files/put",
    { ...meta(), ...fields },
    "private bytes",
  );
  const { id } = (await uploaded.json()).data;
  const album = {
    ...fields,
    agentId,
    items: [{ id, part: "9", caption: "private caption", forwarded: false }],
  };
  const replyTo = (await post(credential, "files/send", album)).data.id;
  expect(
    (await post(credential, "files/send", { ...album, thread: "13" })).data.id,
  ).toBe(replyTo);
  await desk.until(() => desk.texts().length === 1);
  expect(desk.of("message")[0]).toMatchObject({ thread: "12", ...pick });
  const startedAt = new Date().toISOString();
  await post(token, "agent/event", {
    kind: "state",
    seq: 1,
    instance: "file-test",
    program: "codex",
    caps: [],
    runs: [{ id: replyTo, startedAt, thread: "13" }],
  });
  await stream.until(() => stream.of("state").length === 1);
  expect(stream.of("state")[0].runs).toEqual([
    { id: replyTo, startedAt, thread: "12", ref: "9" },
  ]);
  expect(stream.state.raw).not.toMatch(
    /private caption|private bytes|private\.pdf/,
  );
  const used = { in: 42, cached: 2, out: 5, ms: 37 };
  expect(
    (
      await upload(
        token,
        "agent/files/answer",
        { ...answer(replyTo), used },
        "result",
      )
    ).status,
  ).toBe(200);
  expect(
    (
      await post(token, "agent/files/text", {
        linkId,
        replyTo,
        ref: `${replyTo}.1`,
        text: "Interrupted",
        format: "md",
        resume: true,
      })
    ).status,
  ).toBe(200);
  await stream.until(() => stream.texts().length === 2);
  expect(stream.of("message").map((part) => part.thread)).toEqual(["12", "12"]);
  expect(stream.of("message")[0]).toMatchObject({ used });
  expect(stream.of("message")[0]).not.toHaveProperty("format");
  expect(stream.of("message")[1]).toMatchObject({ resume: true, format: "md" });
  expect(
    (
      await post(token, "agent/files/text", {
        linkId,
        replyTo,
        ref: `${replyTo}.2`,
        text: "x",
        format: "html",
      })
    ).status,
  ).toBe(422);
});

it("only identifies the current inbox to an events listener while linked", async () => {
  const older = await agent();
  expect(older.of("ready")[0].person).not.toHaveProperty("telegram");
  const current = await listen(token, `${instance}&files=1&events=1`);
  expect(current.of("ready")[0].person.telegram).toBe(to.id);
  await post(credential, "unlink", { chat: to });
  await current.until(() => current.of("ready").length === 2);
  expect(current.of("ready")[1].person).not.toHaveProperty("telegram");
  await current.close();
});

it("validates each set position and projects it with the right reply", async () => {
  const current = await listen(token, `${instance}&files=1&events=1`);
  expect(current.of("ready")[0].sets).toBe(1);
  const stream = await listen(credential, "stream?files=1&events=1");
  const { messageId } = await sendAlbum();
  const fields = answer(messageId);
  const send = (set: unknown, ref = fields.ref) =>
    upload(token, "agent/files/answer", { ...fields, ref, set }, "data");
  for (const set of [
    { n: 0, of: 3 },
    { n: 1, of: 1 },
    { n: 2, of: 2 },
    { n: 1, of: 11 },
    { n: 1, of: 2.1 },
    { n: 1, of: 2, extra: true },
  ])
    await refusal(await send(set), 422, "input");
  await refusal(await send(undefined, `${fields.ref}.2`), 422, "input");
  expect((await send({ n: 1, of: 2 })).status).toBe(200);
  expect((await send({ n: 2, of: 2 }, `${fields.ref}.2`)).status).toBe(200);
  await stream.until(() => stream.texts().length === 2);
  expect(stream.of("message")).toMatchObject(
    [1, 2].map((n) => ({ set: { n, of: 2 }, replyTo: { id: messageId } })),
  );
});
