import { afterAll, beforeAll, expect, it } from "vitest";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 120_000);
afterAll(() => w.database.close());

it("gives an agent with its own set no trace of the hidden project", async () => {
  const leaks: string[] = [];
  let calls = 0;
  for (const op of w.reads)
    for (const input of w.inputs(op, w.management)) {
      calls++;
      const text = await w.answer(w.agentB, op.name, input);
      const found = w.trace(text, input, w.management);
      if (text.startsWith("CRASH") && !text.includes("grant service"))
        leaks.push(`${op.name} ${JSON.stringify(input)} ${text}`);
      if (found) leaks.push(`${op.name} ${JSON.stringify(input)}: ${found}`);
    }
  expect(calls).toBeGreaterThan(w.reads.length);
  expect(leaks).toEqual([]);
}, 120_000);
