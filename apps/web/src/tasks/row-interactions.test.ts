import { describe, expect, it } from "vitest";
import { keyCaps, shortcuts, taskReference } from "../keyboard/shortcuts";
import { isRepeatedRowClick, swipeDirection } from "../ui/useSwipe";

describe("row activation", () => {
  it("accepts keyboard and single click and ignores repeated clicks", () => {
    expect([0, 1, 2, 3].map(isRepeatedRowClick)).toEqual([
      false,
      false,
      true,
      true,
    ]);
  });
  it("preserves editor undo, shows platform keys and formats copied references", () => {
    expect(shortcuts.undo).not.toHaveProperty("inInputs", true);
    expect(keyCaps("undo", false)).toContainEqual(["Ctrl+Z"]);
    expect(keyCaps("undo", true)).toContainEqual(["⌘Z"]);
    expect(taskReference({ num: 12, title: "Review <draft>" })).toBe(
      "Z-12 Review <draft>",
    );
  });
  it("commits deliberate distances and quick flicks in either direction", () => {
    expect(swipeDirection(125, 0, 350)).toBe("right");
    expect(swipeDirection(-40, -700, 350)).toBe("left");
    expect(swipeDirection(40, -700, 350)).toBeNull();
    expect(swipeDirection(20, 800, 350)).toBeNull();
  });
});
