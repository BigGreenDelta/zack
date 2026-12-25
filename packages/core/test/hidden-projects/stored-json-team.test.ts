import { afterAll, beforeAll, expect, it } from "vitest";
import { plant, tracesFor } from "./stored.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

it("gives a Team member nothing a JSON column names of the hidden project", async () => {
  const ids = await plant();
  expect(await tracesFor(w.tom, ids)).toEqual([]);
}, 300_000);
