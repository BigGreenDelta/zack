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
  lineWork,
  telegramLink,
} from "../../../../packages/core/src/db/schema-ours";
import { lineOpen, unlink } from "../../../../packages/core/src/line";
import { chat, doorOf } from "./line-test";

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
const { post, listen } = doorOf(() => ({ db: database.db, bus }));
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
