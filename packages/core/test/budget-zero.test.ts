import { afterAll, beforeAll, expect, it } from "vitest";
import { reserve } from "../src/ai/budget.ts";
import { createTestDb } from "../src/db/testing.ts";
import { schema } from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
beforeAll(async () => {
  database = await createTestDb();
  await database.db.insert(schema.workspaceSetting).values({});
});
afterAll(() => database.close());

const free = () =>
  reserve(database.db, {
    job: "source.voice",
    tier: "fast",
    model: "my-model",
    micros: 0,
  });
const budget = (aiBudgetCents: number) =>
  database.db.update(schema.workspaceSetting).set({ aiBudgetCents });

it("a budget of 0 turns AI off, also for a model that costs nothing", async () => {
  await budget(1);
  expect(await free()).toHaveProperty("id");
  await budget(0);
  expect(await free()).toHaveProperty("refused");
});
