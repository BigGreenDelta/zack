import { afterAll, beforeAll, expect, it } from "vitest";
import * as w from "./world.ts";

/** Calls a share of all writes at a project its caller may not see. */
export function refuses(
  title: string,
  {
    who,
    world,
    part,
    of,
  }: {
    who: "tom" | "agentA" | "agentB";
    world: "management" | "regular";
    part: number;
    of: number;
  },
) {
  beforeAll(() => w.createWorld(), 300_000);
  afterAll(() => w.database.close());
  it(`lets ${title} change nothing out of sight, and says nothing about it (${part}/${of})`, async () => {
    const wrong: string[] = [];
    const crashed: string[] = [];
    let calls = 0;
    for (const [index, op] of w.writes.entries()) {
      if (index % of !== part - 1) continue;
      for (const input of w.inputs(op, w[world], true)) {
        calls++;
        const { text, changed } = await w.attempt(
          w[who],
          op.name,
          input,
          w[world],
        );
        const what = `${op.name} ${JSON.stringify(input)}`;
        const found = w.trace(text, input, w[world]);
        if (found) wrong.push(`${what} says ${found}`);
        const bad = changed.filter(
          (key) => !key.startsWith("outside") || who !== "tom",
        );
        if (bad.length)
          wrong.push(
            `${what} changed ${bad.join(", ")}: ${text.slice(0, 200)}`,
          );
        if (text.startsWith("CRASH")) crashed.push(`${what} ${text}`);
      }
    }
    console.log(
      `${title} ${part}/${of}: ${calls} writes, ${crashed.length} crashed\n${crashed.join("\n").slice(0, 3000)}`,
    );
    expect(calls).toBeGreaterThan(100);
    expect(wrong).toEqual([]);
  }, 300_000);
}

/** The same calls by someone who may: how many operations reach the project. */
export function reaches(part: number, of: number) {
  beforeAll(() => w.createWorld(), 300_000);
  afterAll(() => w.database.close());
  it(`changes the project when a founder makes the same calls (${part}/${of})`, async () => {
    const reached: string[] = [];
    const missed: string[] = [];
    const share = w.writes.filter((_, index) => index % of === part - 1);
    for (const op of share) {
      let last = "";
      let done = false;
      for (const input of w.inputs(op, w.management, true)) {
        const { text, changed } = await w.attempt(
          w.founder,
          op.name,
          input,
          w.management,
        );
        last = text;
        done = changed.some((key) => !key.startsWith("outside"));
        if (done) break;
      }
      if (done) reached.push(op.name);
      else missed.push(`${op.name} ${last.slice(0, 90)}`);
    }
    console.log(
      `REACHED ${reached.length} of ${share.length}\nMISSED ${missed.join("\nMISSED ")}`,
    );
    expect(reached.length).toBeGreaterThan(share.length / 6);
  }, 300_000);
}
