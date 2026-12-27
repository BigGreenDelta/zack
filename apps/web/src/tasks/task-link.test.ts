import type { MouseEvent } from "react";
import { describe, expect, it } from "vitest";
import { plainClick, taskNumber, taskPageNumber } from "./task-link";

describe("task links", () => {
  it.each(["/alle/Z-299", "/t/z-299/"])("recognizes task page %s", (path) => {
    expect(taskPageNumber(path)).toBe(299);
  });

  it.each(["/alle", "/t/299", "/wiki/Z-299", "/alle/Z-299/more"])(
    "ignores %s outside task pages",
    (path) => expect(taskPageNumber(path)).toBeUndefined(),
  );

  it.each(["Z-299", "z-299"])("reads %s", (ref) => {
    expect(taskNumber(ref)).toBe(299);
  });

  it.each(["299", "Z-0", "Z-2147483648", "Z-1.5", "Z-1x", "OTHER-299"])(
    "does not open a task for %s",
    (ref) => expect(taskNumber(ref)).toBeUndefined(),
  );

  it.each(["/alle/Home-12", "/tasks/home-12", "/t/HOME-12/"])(
    "preserves the prefix in %s",
    (path) => expect(taskPageNumber(path)).toBe("HOME-12"),
  );
  it.each(["/tasks/H-1", "/tasks/HOME-0", "/t/Home-2147483648"])(
    "rejects invalid task addresses %s",
    (path) => expect(taskPageNumber(path)).toBeUndefined(),
  );

  it("handles only a plain left click", () => {
    const click = (props: Partial<MouseEvent>) =>
      plainClick({ button: 0, ...props } as MouseEvent);
    expect(click({})).toBe(true);
    expect(click({ ctrlKey: true })).toBe(false);
    expect(click({ shiftKey: true })).toBe(false);
    expect(click({ metaKey: true })).toBe(false);
    expect(click({ ctrlKey: true, shiftKey: true })).toBe(false);
    expect(click({ button: 1 })).toBe(false);
    expect(click({ button: 2 })).toBe(false);
  });
});
