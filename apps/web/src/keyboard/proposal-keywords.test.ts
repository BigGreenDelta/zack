import { t } from "@zack/i18n";
import { expect, it } from "vitest";
import { type RankableItem, scorePaletteItem } from "./palette-rank";
import { approveKeywords, discardKeywords } from "./proposal-keywords";

it.each([
  ["en", "Approve draft", "approve"],
  ["en", "Approve proposal", "approve"],
  ["en", "Discard draft", "discard"],
  ["en", "Discard proposal", "discard"],
  ["de", "Entwurf freigeben", "approve"],
  ["de", "Vorschlag freigeben", "approve"],
  ["de", "Entwurf verwerfen", "discard"],
  ["de", "Vorschlag verwerfen", "discard"],
] as const)("ranks %s query '%s' first", (language, query, expected) => {
  const items: RankableItem[] = [
    { id: "task", label: query, category: "result", serverMatched: true },
    {
      id: "approve",
      label: t(language, "webKeyboard.approveDraft"),
      keywords: approveKeywords,
      category: "task-verb",
    },
    {
      id: "discard",
      label: t(language, "webKeyboard.rejectDraft"),
      keywords: discardKeywords,
      category: "task-verb",
    },
  ];
  items.sort((a, b) => scorePaletteItem(b, query) - scorePaletteItem(a, query));
  expect(items[0].id).toBe(expected);
});
