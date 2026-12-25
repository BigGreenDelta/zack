import { randomBytes } from "node:crypto";
import {
  type Actor,
  callOp,
  EventBus,
  maxFileSize,
  provisionActor,
  schema,
} from "@zack/core";
import { maxVoiceSize } from "@zack/core/file-limit";
import { createTestDb } from "@zack/core/testing";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { errorText } from "../lib/api";
import { uploadFile } from "../lib/upload";
import { download, upload } from "./http.server";
import { fileTurn, turns } from "./turns";

const state = vi.hoisted(() => ({
  runtime: null as unknown,
  reading: 0,
  most: 0,
}));
// Counts how many files are read from the database at the same time.
vi.mock("@zack/core", async (load) => {
  const core = await load<typeof import("@zack/core")>();
  const getFile: typeof core.getFile = async (...input) => {
    state.most = Math.max(state.most, ++state.reading);
    try {
      return await core.getFile(...input);
    } finally {
      state.reading--;
    }
  };
  return { ...core, getFile };
});
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

const origin = "https://zack.example.test";
const mb = 1024 * 1024;
let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let authorization: string;
const ctx = () => ({
  db: database.db,
  actor: owner,
  via: "api" as const,
  now: new Date(),
});

beforeAll(async () => {
  database = await createTestDb();
  state.runtime = { db: database.db, bus: new EventBus() };
  vi.stubEnv("BETTER_AUTH_URL", origin);
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret");
  const [user] = await database.db
    .insert(schema.user)
    .values({
      id: "owner",
      name: "Owner",
      email: "owner@example.test",
      emailVerified: true,
    })
    .returning();
  owner = await provisionActor(database.db, user);
  const { token } = await callOp(ctx(), "token.create", {
    name: "Test",
    actor: owner.handle,
  });
  authorization = `Bearer ${token}`;
}, 60_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  await database?.close();
});

const fetchFile = (id: string) =>
  download(
    new Request(`${origin}/api/v1/files/${id}`, { headers: { authorization } }),
    id,
  );
/** Long enough for an answer that does not have to wait. */
const soon = () => new Promise((resolve) => setTimeout(resolve, 300, "waits"));

async function send(data: Uint8Array<ArrayBuffer>, name = "plan.pdf") {
  const body = new FormData();
  body.set("file", new File([data], name));
  // Clients say the length; a Request made here does not have it by itself.
  const form = new Response(body);
  const bytes = await form.arrayBuffer();
  const response = await upload(
    new Request(`${origin}/api/v1/files`, {
      method: "POST",
      headers: {
        authorization,
        "content-type": form.headers.get("content-type") ?? "",
        "content-length": String(bytes.byteLength),
      },
      body: bytes,
    }),
  );
  return { status: response.status, ...(await response.json()) };
}

it("takes a file of exactly 50 MB and gives back the same bytes", async () => {
  expect(maxFileSize).toBe(50 * mb);
  const data = new Uint8Array(randomBytes(maxFileSize));
  const sent = await send(data);
  expect(sent.status).toBe(201);
  expect(sent.data.size).toBe(maxFileSize);
  const response = await fetchFile(sent.data.id);
  expect(response.headers.get("content-length")).toBe(String(maxFileSize));
  expect(Buffer.from(await response.arrayBuffer()).equals(data)).toBe(true);
}, 120_000);

it("refuses one byte more, in the server and in the database", async () => {
  const data = new Uint8Array(maxFileSize + 1);
  expect(await send(data)).toMatchObject({
    status: 422,
    error: { message: "Files must be 50 MB or smaller." },
  });
  // Far over the limit, the body is not read to its end.
  expect(await send(new Uint8Array(maxFileSize + mb))).toMatchObject({
    status: 422,
    error: { message: "Files must be 50 MB or smaller." },
  });
  // The database has a check of its own, set by migrations-ours.
  const row = (size: number) =>
    database.db
      .insert(schema.file)
      .values({
        name: "a",
        mime: "b",
        size,
        data: Buffer.alloc(size),
        createdBy: owner.id,
      })
      .then(
        () => "stored",
        (error) => String(error.cause),
      );
  expect(await row(maxFileSize)).toBe("stored");
  expect(await row(maxFileSize + 1)).toContain("file_size");
}, 120_000);

it("keeps recordings at 10 MB", async () => {
  const { data } = await send(new Uint8Array(maxVoiceSize + 1), "memo.mp3");
  await expect(
    callOp(ctx(), "source.voice", { fileId: data.id }),
  ).rejects.toThrow("Files must be 10 MB or smaller.");
  const transcribe = vi.fn(async () => "Hello");
  await expect(
    callOp({ ...ctx(), transcriber: { transcribe } }, "source.transcribe", {
      fileId: data.id,
    }),
  ).rejects.toThrow("Files must be 10 MB or smaller.");
  expect(transcribe).not.toHaveBeenCalled();
}, 60_000);

it("lets as many through as there are turns, in the order they came", async () => {
  const take = turns(2);
  const order: number[] = [];
  const first = await take();
  const second = await take();
  const later = [3, 4].map((n) => take().then(() => order.push(n)));
  await soon();
  expect(order).toEqual([]);
  first[Symbol.dispose]();
  await later[0];
  expect(order).toEqual([3]);
  second[Symbol.dispose]();
  await later[1];
  expect(order).toEqual([3, 4]);
});

it("reads one large file at a time and frees the turn before it is sent", async () => {
  const { data: file } = await send(new Uint8Array(2 * mb));
  state.most = 0;
  // Nobody takes the bodies here, and still every answer comes.
  const answers = await Promise.all([1, 2, 3, 4].map(() => fetchFile(file.id)));
  expect(answers.map(({ status }) => status)).toEqual([200, 200, 200, 200]);
  expect(state.most).toBe(1);
  // A file that cannot be read gives its turn back too.
  await database.db
    .update(schema.file)
    .set({ deletedAt: new Date().toISOString() });
  expect((await fetchFile(file.id)).status).toBe(404);
  await database.db.update(schema.file).set({ deletedAt: null });
  expect((await fetchFile(file.id)).status).toBe(200);
}, 60_000);

it("shares the turn between uploads and downloads; small files do not wait", async () => {
  const { data: large } = await send(new Uint8Array(2 * mb));
  const { data: little } = await send(new Uint8Array(1000));
  const turn = await fileTurn(maxFileSize);
  const waiting = [
    fetchFile(large.id).then(({ status }) => status),
    send(new Uint8Array(2 * mb)).then(({ status }) => status),
  ];
  expect((await fetchFile(little.id)).status).toBe(200);
  expect((await send(new Uint8Array(1000))).status).toBe(201);
  expect(await Promise.race([...waiting, soon()])).toBe("waits");
  turn?.[Symbol.dispose]();
  expect(await Promise.all(waiting)).toEqual([200, 201]);
}, 60_000);

it("leaves the body of a fifth large upload unread until one is done", async () => {
  const uploads = [1, 2, 3, 4, 5].map(() => {
    const state = { read: false, end: () => {}, status: 0 };
    const body = new ReadableStream<Uint8Array>(
      {
        pull(controller) {
          state.read = true;
          return new Promise<void>((resolve) => {
            state.end = () => {
              state.end = () => {};
              controller.close();
              resolve();
            };
          });
        },
      },
      { highWaterMark: 0 },
    );
    const done = upload(
      new Request(`${origin}/api/v1/files`, {
        method: "POST",
        headers: { authorization, "content-type": "multipart/form-data; b=1" },
        body,
        duplex: "half",
      } as RequestInit),
    ).then(({ status }) => {
      state.status = status;
    });
    return { state, done };
  });
  await soon();
  const read = () => uploads.map(({ state }) => state.read);
  expect(read().filter(Boolean)).toHaveLength(4);
  // Small ones pass.
  expect((await send(new Uint8Array(1000))).status).toBe(201);
  const first = uploads.find(({ state }) => state.read);
  first?.state.end();
  await first?.done;
  await soon();
  expect(read()).toEqual([true, true, true, true, true]);
  for (const { state } of uploads) state.end();
  await Promise.all(uploads.map(({ done }) => done));
  // An empty body is no file: refused, and its place is free again.
  expect(uploads.map(({ state }) => state.status)).toEqual(Array(5).fill(422));
}, 60_000);

it("says the limit in the browser before anything is sent", async () => {
  const fetch = vi.fn(async () =>
    Response.json({ ok: true, data: { id: "1", name: "a", mime: "b" } }),
  );
  vi.stubGlobal("fetch", fetch);
  const file = (size: number) => new File([new Uint8Array(size)], "plan.pdf");
  const refusal = (size: number, max?: number) =>
    uploadFile(file(size), max).then(
      () => "sent",
      (error) => [errorText(error, "en"), errorText(error, "de")],
    );
  expect(await refusal(maxFileSize)).toBe("sent");
  expect(fetch).toHaveBeenCalledTimes(1);
  expect(await refusal(maxFileSize + 1)).toEqual([
    "Files can be 50 MB at most.",
    "Dateien dürfen höchstens 50 MB groß sein.",
  ]);
  expect(await refusal(maxVoiceSize + 1, maxVoiceSize)).toEqual([
    "Files can be 10 MB at most.",
    "Dateien dürfen höchstens 10 MB groß sein.",
  ]);
  expect(fetch).toHaveBeenCalledTimes(1);
});
