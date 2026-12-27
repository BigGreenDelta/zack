import { expect, it, vi } from "vitest";
import { commentBlocksShortcut } from "./registry";

it("keeps plain panel keys quiet only while a comment draft is open", () => {
  const key = { key: "s", ctrlKey: false, metaKey: false, altKey: false };
  const querySelector = vi.fn().mockReturnValue(null);
  vi.stubGlobal("document", { querySelector });
  try {
    expect(commentBlocksShortcut("panel", key)).toBe(false);
    querySelector.mockReturnValue({});
    expect(commentBlocksShortcut("panel", key)).toBe(true);
    expect(commentBlocksShortcut("app", key)).toBe(false);
    expect(commentBlocksShortcut("panel", { ...key, ctrlKey: true })).toBe(
      false,
    );
    expect(commentBlocksShortcut("panel", { ...key, metaKey: true })).toBe(
      false,
    );
    expect(commentBlocksShortcut("panel", { ...key, key: "Escape" })).toBe(
      false,
    );
  } finally {
    vi.unstubAllGlobals();
  }
});

it.each(["[role='dialog']", ".task-page"])(
  "protects a blurred comment in %s from task shortcuts",
  (surface) => {
    vi.stubGlobal("document", {
      querySelector: (selector: string) =>
        selector.includes(surface) &&
        selector.endsWith(" [data-comment-draft]"),
    });
    try {
      for (const key of ["s", "x", "F"]) {
        expect(
          commentBlocksShortcut("panel", {
            key,
            ctrlKey: false,
            metaKey: false,
            altKey: false,
          }),
        ).toBe(true);
      }
    } finally {
      vi.unstubAllGlobals();
    }
  },
);
