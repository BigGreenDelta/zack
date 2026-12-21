import { describe, expect, it } from "vitest";
import { ownsSpace, peekActions } from "./TaskPeek";

/** A stand-in element that matches selectors naming its tag or role. */
const element = (tag: string, extra: Partial<HTMLElement> = {}) =>
  ({
    matches: (selector: string) =>
      selector
        .split(",")
        .map((part) => part.trim())
        .some((part) => part === tag),
    ...extra,
  }) as unknown as EventTarget;

describe("task peek", () => {
  it("takes Space from the list but leaves it to fields and controls", () => {
    expect(ownsSpace(null)).toBe(false);
    // The row's own link and the list itself: Space peeks.
    expect(ownsSpace(element("a"))).toBe(false);
    expect(ownsSpace(element("div"))).toBe(false);
    // Fields, buttons and editors keep their Space.
    expect(ownsSpace(element("input"))).toBe(true);
    expect(ownsSpace(element("textarea"))).toBe(true);
    expect(ownsSpace(element("button"))).toBe(true);
    expect(ownsSpace(element("div", { isContentEditable: true }))).toBe(true);
  });

  it("offers only the quick actions the status allows", () => {
    expect(peekActions("todo")).toEqual({
      done: true,
      today: false,
      backlog: true,
    });
    expect(peekActions("backlog")).toEqual({
      done: true,
      today: true,
      backlog: false,
    });
    expect(peekActions("doing")).toEqual({
      done: true,
      today: false,
      backlog: true,
    });
    expect(peekActions("done")).toEqual({
      done: false,
      today: false,
      backlog: false,
    });
    expect(peekActions("draft")).toEqual({
      done: false,
      today: false,
      backlog: false,
    });
  });
});
