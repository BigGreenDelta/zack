import { expect, it, vi } from "vitest";
import { publishShortcut } from "./shortcut";

it("publishes only from the title or the active editor", () => {
  class Field {
    constructor(private title = false) {}
    hasAttribute(name: string) {
      return name === "data-draft-title" && this.title;
    }
  }
  vi.stubGlobal("HTMLElement", Field);
  try {
    const paragraph = new Field();
    const editor = { contains: (target: unknown) => target === paragraph };
    const press = (target: Field, options = {}) =>
      publishShortcut(
        {
          key: "Enter",
          target,
          ctrlKey: true,
          metaKey: false,
          ...options,
        } as unknown as KeyboardEvent,
        editor as unknown as HTMLElement,
      );
    expect(press(new Field())).toBe(false);
    expect(press(new Field(true))).toBe(true);
    expect(press(paragraph, { ctrlKey: false, metaKey: true })).toBe(true);
    expect(press(paragraph, { ctrlKey: false })).toBe(false);
    expect(press(paragraph, { isComposing: true })).toBe(false);
  } finally {
    vi.unstubAllGlobals();
  }
});
