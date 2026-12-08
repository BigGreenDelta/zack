import { schema } from "@zack/core";
import { createTestDb } from "@zack/core/testing";
import { afterAll, beforeAll, expect, it, onTestFinished, vi } from "vitest";
import { receiveSlack } from "./handlers";
import { signSlackBody, verifySlackSignature } from "./signature";

const runtime = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock("../runtime.server", () => ({ getRuntime: runtime.get }));
vi.mock("./worker", () => ({ runSlackJobs: vi.fn(async () => undefined) }));

let database: Awaited<ReturnType<typeof createTestDb>>;
const key = "test-signing-key";

beforeAll(async () => {
  database = await createTestDb();
  runtime.get.mockResolvedValue(database);
  vi.stubEnv("SLACK_SIGNING_SECRET", key);
  vi.stubEnv("SLACK_BOT_TOKEN", "test-token");
}, 30_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await database?.close();
});

function request(
  body: string,
  secret = key,
  timestamp = String(Math.floor(Date.now() / 1000)),
) {
  return new Request("http://localhost/api/slack/events", {
    method: "POST",
    body,
    headers: {
      "x-slack-request-timestamp": timestamp,
      "x-slack-signature": signSlackBody(
        secret,
        timestamp,
        new TextEncoder().encode(body),
      ),
    },
  });
}

it("verifies the raw body and rejects stale, future, wrong-secret and modified input", async () => {
  const now = Date.UTC(2026, 0, 1);
  const clock = vi.spyOn(Date, "now").mockReturnValue(now);
  onTestFinished(() => {
    clock.mockRestore();
  });

  const body = '{ "challenge": "Grüße", "type": "url_verification" }';
  expect(await (await receiveSlack(request(body), "events")).json()).toEqual({
    challenge: "Grüße",
  });
  expect(
    (await receiveSlack(request(body, "wrong secret"), "events")).status,
  ).toBe(401);
  for (const offset of [-301, 301]) {
    const stamp = String(now / 1000 + offset);
    expect(
      (await receiveSlack(request(body, key, stamp), "events")).status,
      `timestamp offset ${offset}s`,
    ).toBe(401);
  }
  expect(
    verifySlackSignature(
      request(body).headers,
      new TextEncoder().encode(`${body}\n`),
      key,
    ),
  ).toBe(false);
});

it("acknowledges concurrently replayed Slack event IDs with only one persisted invocation", async () => {
  const body = JSON.stringify({
    type: "event_callback",
    team_id: "T111",
    event_id: "EV111",
    event: {
      type: "app_mention",
      channel: "C111",
      user: "U111",
      ts: "123.456",
      text: "Bitte das Angebot prüfen",
    },
  });
  const responses = await Promise.all([
    receiveSlack(request(body), "events"),
    receiveSlack(request(body), "events"),
  ]);
  expect(responses.map((response) => response.status)).toEqual([200, 200]);
  expect(await database.db.select().from(schema.slackJob)).toMatchObject([
    { id: "T111:turn:C111:123.456" },
  ]);
});
