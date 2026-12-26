import { expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import { callOp, schema } from "../src/index.ts";

it("checks the description inside a write, independently of other fields", async () => {
  const database = await createTestDb();
  try {
    const { db, background } = database;
    const [actor] = await db
      .insert(schema.actor)
      .values({
        kind: "human",
        role: "owner",
        name: "River",
        handle: "river",
      })
      .returning();
    const ctx = { db, now: new Date(), actor, via: "api" as const, background };
    const { num: id } = await callOp(ctx, "task.create", {
      title: "Inventory",
    });
    const save = (body: string | null, expectedBody?: string | null) =>
      callOp(ctx, "task.update", { id, body, expectedBody });
    const results = await Promise.allSettled([
      save("red", null),
      save("blue", null),
    ]);
    expect(
      results.filter((result) => result.status === "fulfilled"),
    ).toHaveLength(1);
    expect(
      results.find((result) => result.status === "rejected")?.reason,
    ).toMatchObject({ code: "conflict" });
    const first = (await callOp(ctx, "task.get", { id })).body;
    expect(["red", "blue"]).toContain(first);
    await save(first, null);
    await callOp(ctx, "task.update", {
      id,
      title: "Stock",
      expectedBody: null,
    });
    await save("green", first);
    await expect(save(null, first)).rejects.toMatchObject({ code: "conflict" });
    expect(await callOp(ctx, "task.get", { id })).toMatchObject({
      title: "Stock",
      body: "green",
    });
    await save(null, "green");
    await save("legacy");
    await save("no check");
    expect((await callOp(ctx, "task.get", { id })).body).toBe("no check");
  } finally {
    await database.close();
  }
});
