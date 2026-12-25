import { afterAll, beforeAll, expect, it } from "vitest";
import { plant, tracesFor, without } from "./stored.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

it("takes back what a JSON column names once the project is lost", async () => {
  const ids = await plant();
  await without(async () => {
    expect(await tracesFor(w.founder, ids)).toEqual([]);
  });
}, 300_000);
