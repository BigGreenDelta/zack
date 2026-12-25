import { afterAll, beforeAll, expect, it } from "vitest";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

it("gives a Team member no trace of the hidden project in any read", async () => {
  const leaks: string[] = [];
  let calls = 0;
  for (const op of w.reads)
    for (const input of w.inputs(op, w.management)) {
      calls++;
      const text = await w.answer(w.tom, op.name, input);
      const found = w.trace(text, input, w.management);
      if (text.startsWith("CRASH") && !text.includes("grant service"))
        leaks.push(`${op.name} ${JSON.stringify(input)} ${text}`);
      if (found) leaks.push(`${op.name} ${JSON.stringify(input)}: ${found}`);
    }
  expect(calls).toBeGreaterThan(w.reads.length);
  expect(leaks).toEqual([]);
}, 300_000);
