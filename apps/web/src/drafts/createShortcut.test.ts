import { expect, it } from "vitest";
import { createShortcut } from "./createShortcut";

it("creates a recurring task on Ctrl or Cmd+Enter without stealing a newline or composition", () => {
  const enter = {
    key: "Enter",
    ctrlKey: false,
    metaKey: false,
    isComposing: false,
    keyCode: 13,
  };
  expect(createShortcut(enter)).toBe(false);
  expect(createShortcut({ ...enter, ctrlKey: true })).toBe(true);
  expect(createShortcut({ ...enter, metaKey: true })).toBe(true);
  expect(createShortcut({ ...enter, metaKey: true, isComposing: true })).toBe(
    false,
  );
  expect(createShortcut({ ...enter, ctrlKey: true, keyCode: 229 })).toBe(false);
});
