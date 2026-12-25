import { translator } from "@zack/i18n";
import { describe, expect, it } from "vitest";
import { parseMarkdown } from "./editor/extensions";
import {
  buildSections,
  freeSlug,
  matchesTitle,
  outline,
  slugify,
  tidyMarkdown,
  visibleRows,
} from "./model";

describe("wiki tree", () => {
  const doc = (
    id: string,
    parentId: string | null,
    project: string | null,
  ) => ({
    id,
    slug: id,
    title: id,
    kind: "note" as const,
    entityType: null,
    draft: false,
    ownerId: null,
    parentId,
    project,
    sort: 0,
    standUpdatedAt: null,
    verifiedAt: null,
    verifyEveryDays: null,
    staleFlaggedAt: null,
    fadedAt: null,
    createdAt: "2026-12-07 18:10:50.17+00",
    updatedAt: "2026-12-07 18:10:50.17+00",
    editor: null,
    pinnedAt: null,
    archivedAt: null,
    stale: false,
    faded: false,
  });

  it("groups by project and nests children, orphans at the top", () => {
    const sections = buildSections(
      [
        doc("a", null, null),
        doc("b", "a", null),
        doc("c", "gone", null),
        doc("d", null, "tonregal"),
      ],
      [{ slug: "tonregal", name: "Tonregal" }],
      "de",
    );
    expect(sections.map((s) => s.label)).toEqual(["Allgemein", "Tonregal"]);
    expect(sections[0].nodes.map((n) => n.slug)).toEqual(["a", "c"]);
    expect(
      visibleRows(sections, new Set(["a"])).map((r) => r.node.slug),
    ).toEqual(["a", "c", "d"]);
  });

  it("matches titles by word starts, umlauts spelled either way", () => {
    expect(matchesTitle("Release-Prozess für Q4", "rel pro")).toBe(true);
    expect(matchesTitle("Übergabe an den Kunden", "uebergabe")).toBe(true);
    expect(matchesTitle("Übergabe an den Kunden", "über kun")).toBe(true);
    expect(matchesTitle("Onboarding", "board")).toBe(true);
    expect(matchesTitle("Onboarding", "x")).toBe(false);
  });

  it("lists headings 1-3 for the page outline", () => {
    const doc = parseMarkdown(
      "# Eins\n\nText\n\n## Zwei **fett**\n\n#### Vier\n\n### Drei",
    );
    expect(outline(doc)).toEqual([
      { level: 1, text: "Eins", index: 0 },
      { level: 2, text: "Zwei fett", index: 1 },
      { level: 3, text: "Drei", index: 3 },
    ]);
  });

  it("makes German slugs", () => {
    expect(slugify("Übergabe für Größen & Maße")).toBe(
      "uebergabe-fuer-groessen-masse",
    );
    expect(slugify("!!!")).toBe("dokument");
    expect(
      freeSlug("Onboarding", new Set(["onboarding", "onboarding-2"])),
    ).toBe("onboarding-3");
    // That address leads to the page for agents.
    expect(freeSlug("For agents", new Set())).toBe("for-agents-2");
  });

  it("collapses blank lines outside fences only", () => {
    expect(tidyMarkdown("a\n\n\n\nb\n```\n\n\n```")).toBe(
      "a\n\nb\n```\n\n\n```",
    );
  });
});

describe("block menu and shortcuts", () => {
  it("finds blocks by German and English words, in design order", async () => {
    const { filterItems, slashItems } = await import("./editor/SlashMenu");
    const items = slashItems(
      { upload: () => {}, newSubpage: () => {} },
      translator("de"),
      () => "de",
    );
    expect(items.map((item) => item.group)).toEqual(
      [...items.map((item) => item.group)].sort(
        (a, b) =>
          ["Grundlagen", "Hervorheben", "Einfügen", "Verlinken"].indexOf(a) -
          ["Grundlagen", "Hervorheben", "Einfügen", "Verlinken"].indexOf(b),
      ),
    );
    const titles = (query: string) =>
      filterItems(items, query).map((item) => item.title);
    expect(titles("tab")).toContain("Tabelle");
    expect(titles("table")).toContain("Tabelle");
    expect(titles("heading")).toContain("Überschrift 2");
    expect(titles("hinweis")).toContain("Hinweis");
    expect(titles("unterseite")).toContain("Neue Unterseite");
    expect(titles("xyz")).toEqual([]);
  });

  it("shows shortcuts as key caps for the platform", async () => {
    const { blockTypes, keyCaps } = await import("./editor/blocks");
    expect(keyCaps("Mod-Shift-8", true)).toEqual(["⌘", "⇧", "8"]);
    expect(keyCaps("Mod-Alt-1", false)).toEqual(["Ctrl", "Alt", "1"]);
    // Every block type of the Formatleiste names its shortcut.
    expect(blockTypes.every((type) => type.keys)).toBe(true);
  });
});
