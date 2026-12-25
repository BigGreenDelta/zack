import { afterAll, beforeAll, expect, it } from "vitest";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 120_000);
afterAll(() => w.database.close());

/** Reads with nothing of a project in them, or nothing in this fixture. */
const unrelated = new Set<string>([]);

it("fills every table that follows a project", () => {
  expect([...new Set(w.problems)]).toEqual([]);
});

// Without this the other files could pass because nothing was asked for.
it("shows the hidden project to those who may see it, in the same reads", async () => {
  const silent: string[] = [];
  const crashed: string[] = [];
  for (const op of w.reads) {
    let found = false;
    let last = "";
    for (const actor of [w.founder, w.agentA, w.boss]) {
      for (const input of w.inputs(op, w.management)) {
        const text = await w.answer(actor, op.name, input);
        if (text.startsWith("CRASH") && !text.includes("grant service"))
          crashed.push(`${op.name} ${JSON.stringify(input)} ${text}`);
        last = `${actor.handle} ${JSON.stringify(input)} ${text.slice(0, 200)}`;
        found = !!w.trace(text, input, w.management);
        if (found) break;
      }
      if (found) break;
    }
    if (!found && !unrelated.has(op.name)) silent.push(`${op.name}: ${last}`);
  }
  expect(crashed).toEqual([]);
  expect(silent).toEqual([]);
}, 120_000);
