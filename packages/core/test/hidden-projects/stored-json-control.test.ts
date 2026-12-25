import { afterAll, beforeAll, expect, it } from "vitest";
import { plant, tracesFor } from "./stored.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

it("shows what the JSON columns name to someone who may see it", async () => {
  const ids = await plant();
  const seen = (await tracesFor(w.founder, ids)).map(
    (line) => line.split(" ")[0],
  );
  for (const op of [
    "source.get",
    "meeting.get",
    "inbox.list",
    "history.list",
    "time.week",
    "key.leases",
  ])
    expect(seen, op).toContain(op);
}, 300_000);
