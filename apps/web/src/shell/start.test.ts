import { describe, expect, it } from "vitest";
import { allTasks, showsDay } from "./start";

describe("what `/` opens with", () => {
  it.each([
    [{}, "all", false],
    [{}, "day", true],
    [{ heute: true }, "all", true],
    [{ heute: true }, "day", true],
    [{ alle: true }, "day", false],
    [{ wer: "mara" }, "day", false],
    [{ wer: "mara" }, "all", false],
  ] as const)("%j with %s", (search, start, day) => {
    expect(showsDay(search, start)).toBe(day);
  });

  it("always has an address for everybody's tasks", () => {
    for (const start of ["all", "day"] as const)
      expect(showsDay(allTasks(start).search, start)).toBe(false);
  });
});
