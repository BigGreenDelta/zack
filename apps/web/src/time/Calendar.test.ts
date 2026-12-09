import { describe, expect, it } from "vitest";
import { untilNow } from "./Calendar";

const hour = 3_600_000;
const day = { date: "2026-12-09", start: 0, end: 24 * hour, blocks: [] };

describe("untilNow", () => {
  it("leaves a range in the past alone", () => {
    expect(untilNow(day, 9 * hour, 10 * hour, 18 * hour)).toEqual({
      start: 9 * hour,
      end: 10 * hour,
    });
  });

  it("cuts a range that runs past now off at now", () => {
    expect(untilNow(day, 17 * hour, 20 * hour, 18.5 * hour)).toEqual({
      start: 17 * hour,
      end: 18.5 * hour,
    });
    // A slot that starts just before now still keeps a quarter hour.
    expect(untilNow(day, 18.5 * hour, 19.5 * hour, 18.6 * hour)).toEqual({
      start: 18.35 * hour,
      end: 18.6 * hour,
    });
  });

  it("gives nothing for a range on a day that has not begun", () => {
    const tomorrow = { ...day, start: 24 * hour, end: 48 * hour };
    const range = untilNow(tomorrow, 34 * hour, 35 * hour, 18 * hour);
    expect(range.start).toBeGreaterThanOrEqual(range.end);
  });
});
