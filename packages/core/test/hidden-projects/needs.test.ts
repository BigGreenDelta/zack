import { afterAll, beforeAll, expect, it } from "vitest";
import { needs, partlyAdmin } from "../../src/acl/needs.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

/**
 * A write that is new here: decide which level it needs in its project, add it
 * to `lists` in src/acl/needs.ts, and to docs/OURS.md if it needs Admin.
 */
it("knows for every write of the registry which level it needs", () => {
  const names = w.writes.map(({ name }) => name);
  expect(names.filter((name) => !needs.has(name))).toEqual([]);
  expect(
    [...needs.keys()].filter((name) => !names.includes(name as never)),
  ).toEqual([]);
  expect(
    [...partlyAdmin.keys()].filter((name) => !names.includes(name as never)),
  ).toEqual([]);
});
