import { describe, expect, it } from "vitest";
import { inlineKey, pendingText } from "./Editors";

const press = (
  key: string,
  mods: { ctrlKey?: boolean; metaKey?: boolean } = {},
) => ({
  key,
  ctrlKey: false,
  metaKey: false,
  ...mods,
});

describe("InlineText keys", () => {
  it("leaves the title or description on Escape, which saves like a click elsewhere", () => {
    expect(inlineKey(press("Escape"), false)).toBe("leave");
    expect(inlineKey(press("Escape"), true)).toBe("leave");
  });

  it("leaves the title on Enter and the description only on Ctrl/Cmd+Enter", () => {
    expect(inlineKey(press("Enter"), false)).toBe("leave");
    expect(inlineKey(press("Enter"), true)).toBeNull();
    expect(inlineKey(press("Enter", { ctrlKey: true }), true)).toBe("leave");
    expect(inlineKey(press("Enter", { metaKey: true }), true)).toBe("leave");
    expect(inlineKey(press("a"), false)).toBeNull();
  });
});

describe("InlineText saving", () => {
  it("saves what was typed after leaving the field", () => {
    expect(pendingText("Notiz die bleibt", "", "", true)).toBe(
      "Notiz die bleibt",
    );
    expect(pendingText("Angebot  senden ", "Angebot", "Angebot", false)).toBe(
      "Angebot senden",
    );
  });

  it("saves nothing when the text did not change or a title would be empty", () => {
    expect(pendingText("Angebot", "Angebot", "Angebot", false)).toBeNull();
    expect(pendingText(" Angebot ", "Angebot", "Angebot", false)).toBeNull();
    expect(pendingText("   ", "Angebot", "Angebot", false)).toBeNull();
    expect(pendingText("", "Alt", "Alt", true)).toBe("");
  });
});
