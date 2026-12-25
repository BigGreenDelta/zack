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

const state = vi.hoisted(() => ({ runtime: null as unknown }));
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

async function send(data: Uint8Array<ArrayBuffer>, name = "plan.pdf") {
  const body = new FormData();
  body.set("file", new File([data], name));
  const response = await upload(
    new Request(`${origin}/api/v1/files`, {
      method: "POST",
      headers: { authorization },
      body,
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
  const response = await download(
    new Request(`${origin}/api/v1/files/${sent.data.id}`, {
      headers: { authorization },
    }),
    sent.data.id,
  );
  expect(response.headers.get("content-length")).toBe(String(maxFileSize));
  expect(Buffer.from(await response.arrayBuffer()).equals(data)).toBe(true);
}, 120_000);

it("refuses one byte more, in the server and in the database", async () => {
  const data = new Uint8Array(maxFileSize + 1);
  expect(await send(data)).toMatchObject({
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
