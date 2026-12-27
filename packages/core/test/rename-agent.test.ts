import { afterAll, beforeAll, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  authenticateToken,
  callOp,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";

let test: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let member: Actor;
const context = (actor: Actor): OpContext => ({
  db: test.db,
  actor,
  via: "api",
  now: new Date(),
  tz: "UTC",
});

beforeAll(async () => {
  test = await createTestDb();
  const [one, two] = await test.db
    .insert(schema.user)
    .values([
      { id: "one", name: "Ada", email: "ada@example.test" },
      { id: "two", name: "Bo", email: "bo@example.test" },
    ])
    .returning();
  owner = await provisionActor(test.db, one);
  member = await provisionActor(test.db, two);
}, 30000);
afterAll(() => test.close());

it("keeps the token, tasks, history and old mentions across a rename", async () => {
  const ctx = context(owner);
  const agent = await callOp(ctx, "agent.create", { handle: "robin" });
  const { token } = await callOp(ctx, "token.create", {
    actor: "robin",
    name: "Local",
  });
  const task = await callOp(ctx, "task.create", {
    title: "Check",
    assignee: "robin",
  });
  const before = await authenticateToken(test.db, token);
  if (!before) throw new Error("Token rejected");
  await callOp(context(before), "comment.add", {
    id: task.num,
    text: "From @robin",
  });
  await callOp(ctx, "actor.update", {
    handle: "robin",
    newHandle: "wren-ada",
    name: "Wren",
  });
  expect(await authenticateToken(test.db, token)).toMatchObject({
    id: agent.id,
    handle: "wren-ada",
  });
  expect(
    await callOp(ctx, "task.list", { assignee: "wren-ada" }),
  ).toMatchObject([{ assignee: "wren-ada" }]);
  expect(await callOp(ctx, "task.list", { assignee: "robin" })).toMatchObject([
    { assignee: "wren-ada" },
  ]);
  expect(
    (await callOp(ctx, "search", { query: "@robin" })).actors,
  ).toMatchObject([{ handle: "wren-ada" }]);
  expect(await callOp(ctx, "history.list", { actor: "robin" })).toContainEqual(
    expect.objectContaining({ actor: "wren-ada" }),
  );
  expect(
    await callOp(ctx, "comment.list", { id: task.num, author: "robin" }),
  ).toMatchObject([{ author: "wren-ada", body: "From @robin" }]);
  const dashed = await callOp(ctx, "comment.add", {
    id: task.num,
    text: "@robin- please",
  });
  expect(await test.db.select().from(schema.inboxItem)).toContainEqual(
    expect.objectContaining({ actorId: agent.id, commentId: dashed.id }),
  );
  const comment = await callOp(ctx, "comment.add", {
    id: task.num,
    text: "Hello @robin and @wren-ada",
  });
  const delivered = await test.db.select().from(schema.inboxItem);
  expect(
    delivered.filter(
      (row) =>
        row.actorId === agent.id &&
        row.kind === "mention" &&
        row.commentId === comment.id,
    ),
  ).toHaveLength(1);
});

it("reserves aliases for the agent's owner and follows the latest claimant", async () => {
  const mine = context(member);
  const admin = context(owner);
  const first = await callOp(mine, "agent.create", {
    handle: "finch",
    name: "Bird",
  });
  await callOp(mine, "actor.update", {
    handle: "finch",
    newHandle: "swift-bo",
  });
  await callOp(admin, "actor.update", {
    handle: "swift-bo",
    newHandle: "kite-bo",
  });
  expect(await callOp(mine, "actor.list", { query: "@finch" })).toMatchObject([
    { id: first.id, handle: "kite-bo" },
  ]);
  await expect(
    callOp(admin, "agent.create", { handle: "finch" }),
  ).rejects.toMatchObject({
    code: "conflict",
    message: expect.stringContaining("remains reserved"),
  });
  await expect(
    callOp(context({ ...owner, language: "de" }), "agent.create", {
      handle: "finch",
    }),
  ).rejects.toThrow("reserviert");
  await expect(
    callOp(admin, "actor.update", {
      handle: owner.handle,
      newHandle: "swift-bo",
    }),
  ).rejects.toMatchObject({ code: "conflict" });
  await callOp(admin, "agent.create", { handle: "hawk" });
  expect(
    await callOp(admin, "actor.update", { handle: "hawk", newHandle: "finch" }),
  ).toMatchObject({ handle: "finch-ada" });
  await expect(
    callOp(mine, "actor.update", { handle: "hawk", newHandle: "hawk-two" }),
  ).rejects.toMatchObject({ code: "forbidden" });
  await callOp(mine, "actor.update", {
    handle: "kite-bo",
    newHandle: "swift-bo",
  });
  const second = await callOp(mine, "agent.create", {
    handle: "finch",
    name: "Bird",
  });
  expect(await callOp(mine, "actor.list", { query: "@finch" })).toMatchObject([
    { id: second.id },
    { handle: "finch-ada" },
  ]);
  expect(await callOp(mine, "actor.list", { query: "kite-bo" })).toMatchObject([
    { id: first.id, handle: "swift-bo" },
  ]);
});

it("lets a person reclaim their own agent's handle", async () => {
  const mine = context(member);
  await callOp(mine, "agent.create", { handle: "pip" });
  await callOp(mine, "actor.update", { handle: "pip", newHandle: "pip-bot" });
  await callOp(mine, "actor.update", {
    handle: member.handle,
    newHandle: "pip",
  });
  expect(await callOp(mine, "actor.list", { query: "@pip" })).toContainEqual(
    expect.objectContaining({ id: member.id, handle: "pip" }),
  );
});
