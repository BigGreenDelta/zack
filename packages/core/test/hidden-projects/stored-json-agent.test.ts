import { afterAll, beforeAll, expect, it } from "vitest";
import { plant, tracesFor } from "./stored.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

it("gives an agent with its own set nothing a JSON column names", async () => {
  const ids = await plant();
  expect(await tracesFor(w.agentB, ids)).toEqual([]);
}, 300_000);
