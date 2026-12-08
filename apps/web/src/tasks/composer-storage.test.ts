import { describe, expect, it } from "vitest";
import { primaryComposerFields } from "./Composer";
import { charCount, splitPastedText, TITLE_LIMIT } from "./composer-storage";

describe("splitPastedText", () => {
  it("splits multi-line clipboard content into line 1 title and remaining details", () => {
    const pasted =
      "Kunden-Feedback aus Call\n1. Export zu langsam\n2. PDF-Vorschau fehlt\nhttps://example.com/call";
    const result = splitPastedText(pasted, "", 0, 0, "");
    expect(result).toEqual({
      title: "Kunden-Feedback aus Call",
      body: "1. Export zu langsam\n2. PDF-Vorschau fehlt\nhttps://example.com/call",
      split: true,
      caret: "Kunden-Feedback aus Call".length,
    });
  });

  it("ignores leading blank lines and appends to existing details", () => {
    const result = splitPastedText(
      "\n\nErste Zeile\n\nZweiter Absatz",
      "",
      0,
      0,
      "Vorhandene Notiz",
    );
    expect(result).toEqual({
      title: "Erste Zeile",
      body: "Vorhandene Notiz\n\nZweiter Absatz",
      split: true,
      caret: "Erste Zeile".length,
    });
  });

  it("splits a single long paragraph at the first sentence when pasted into an empty title", () => {
    const pasted =
      "Export für Kundenportal beschleunigen. Die PDF-Vorschau dauert aktuell über vier Sekunden und blockiert den Tab beim Scrollen durch größere Dokumente.";
    expect(charCount(pasted)).toBeGreaterThan(TITLE_LIMIT);
    const result = splitPastedText(pasted, "", 0, 0, "");
    expect(result?.split).toBe(true);
    expect(result?.title).toBe("Export für Kundenportal beschleunigen.");
    expect(result?.body).toContain("Die PDF-Vorschau dauert aktuell");
  });

  it("returns null for ordinary single-line paste within limit", () => {
    expect(splitPastedText("Kurzer Titel", "", 0, 0, "")).toBeNull();
  });
});

describe("primaryComposerFields", () => {
  it("stays within the four-control budget before + Mehr", () => {
    expect(primaryComposerFields.length).toBeLessThanOrEqual(4);
    expect([...primaryComposerFields]).toEqual([
      "assignee",
      "project",
      "due",
      "priority",
    ]);
  });
});
