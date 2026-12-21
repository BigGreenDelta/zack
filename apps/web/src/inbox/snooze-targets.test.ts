import { describe, expect, it } from "vitest";
import { snoozeTargets } from "./Snooze";

describe("snoozeTargets", () => {
  it("names one row for a card of siblings", () => {
    const rows = [
      { id: "a", taskId: "t1", requestId: null },
      { id: "b", taskId: "t1", requestId: null },
      { id: "c", taskId: "t1", requestId: null },
    ];
    expect(snoozeTargets(rows).map((row) => row.id)).toEqual(["a"]);
  });

  it("groups by request before task", () => {
    const rows = [
      { id: "a", taskId: "t1", requestId: "r1" },
      { id: "b", taskId: "t2", requestId: "r1" },
    ];
    expect(snoozeTargets(rows).map((row) => row.id)).toEqual(["a"]);
  });

  it("keeps unrelated rows apart", () => {
    const rows = [
      { id: "a", taskId: "t1", requestId: null },
      { id: "b", taskId: "t2", requestId: null },
      { id: "c", taskId: null, requestId: null },
      { id: "d", taskId: null, requestId: null },
    ];
    expect(snoozeTargets(rows).map((row) => row.id)).toEqual([
      "a",
      "b",
      "c",
      "d",
    ]);
  });
});
