import { describe, expect, it, vi } from "vitest";
import { inlineKey, leaveField, pendingText, settleDraft } from "./Editors";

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

describe("leaving with text that is not saved", () => {
  const tooLong = new Error("Title is too long: 148/120 characters");

  it("lets the panel close when nothing is pending", async () => {
    const save = vi.fn(async () => {});
    expect(await settleDraft(null, () => null, save)).toEqual({ saved: true });
    expect(save).not.toHaveBeenCalled();
  });

  it("saves what is still pending before the panel closes", async () => {
    const save = vi.fn(async () => {});
    expect(await settleDraft(null, () => "Neuer Text", save)).toEqual({
      saved: true,
    });
    expect(save).toHaveBeenCalledWith("Neuer Text");
  });

  it("keeps the panel open with the reason when that save fails", async () => {
    const save = vi.fn(async () => {
      throw tooLong;
    });
    expect(await settleDraft(null, () => "x".repeat(148), save)).toEqual({
      saved: false,
      failure: tooLong,
    });
  });

  it("waits for a save on its way instead of sending it twice", async () => {
    const save = vi.fn(async () => {});
    const failing = Promise.reject(tooLong);
    failing.catch(() => {});
    expect(await settleDraft(failing, () => "x".repeat(148), save)).toEqual({
      saved: false,
      failure: tooLong,
    });
    expect(save).not.toHaveBeenCalled();

    let pending: string | null = "Erster Text";
    const landing = Promise.resolve().then(() => {
      pending = "Erster Text, ergänzt";
    });
    expect(await settleDraft(landing, () => pending, save)).toEqual({
      saved: true,
    });
    expect(save).toHaveBeenCalledWith("Erster Text, ergänzt");
  });
});

describe("leaving the field", () => {
  it("stays in editing while the save is on its way, so the old text cannot replace the typed one", async () => {
    let finish = () => {};
    const commit = vi.fn(
      () => new Promise<void>((resolve) => (finish = resolve)),
    );
    const setEditing = vi.fn();
    const left = leaveField("new title", commit, setEditing);
    await Promise.resolve();
    expect(commit).toHaveBeenCalledWith("new title");
    expect(setEditing).not.toHaveBeenCalled();
    finish();
    expect(await left).toBeNull();
    expect(setEditing).toHaveBeenCalledWith(false);
  });

  it("stays in editing when the save fails and hands back why", async () => {
    const failure = new Error("Title is too long");
    const setEditing = vi.fn();
    const left = await leaveField(
      "new title",
      () => Promise.reject(failure),
      setEditing,
    );
    expect(left).toBe(failure);
    expect(setEditing).not.toHaveBeenCalledWith(false);
  });

  it("leaves at once when there is nothing to save", async () => {
    const commit = vi.fn();
    const setEditing = vi.fn();
    expect(await leaveField(null, commit, setEditing)).toBeNull();
    expect(commit).not.toHaveBeenCalled();
    expect(setEditing).toHaveBeenCalledWith(false);
  });
});
