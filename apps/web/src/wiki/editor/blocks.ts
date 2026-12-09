import type { ChainedCommands, Editor } from "@tiptap/core";
import type { Translate } from "../../i18n";

/** A block type people can turn text into ("Umwandeln in"). */
export type BlockType = {
  id: string;
  label: (t: Translate) => string;
  /** Tiptap key notation, shown in tooltips (`Mod-Alt-1`). */
  keys?: string;
  glyph: string;
  active: (editor: Editor) => boolean;
  apply: (chain: ChainedCommands) => ChainedCommands;
};

export const blockTypes: BlockType[] = [
  {
    id: "paragraph",
    label: (t) => t("webWiki.text"),
    keys: "Mod-Alt-0",
    glyph: "¶",
    active: (e) =>
      e.isActive("paragraph") &&
      !e.isActive("bulletList") &&
      !e.isActive("orderedList") &&
      !e.isActive("taskList") &&
      !e.isActive("blockquote") &&
      !e.isActive("callout"),
    apply: (c) => c.clearNodes().setParagraph(),
  },
  ...([1, 2, 3] as const).map(
    (level): BlockType => ({
      id: `h${level}`,
      label: (t) => t("webWiki.ueberschrift", { level }),
      keys: `Mod-Alt-${level}`,
      glyph: `H${level}`,
      active: (e) => e.isActive("heading", { level }),
      apply: (c) => c.clearNodes().setHeading({ level }),
    }),
  ),
  {
    id: "bulletList",
    label: (t) => t("webWiki.liste"),
    keys: "Mod-Shift-8",
    glyph: "•",
    active: (e) => e.isActive("bulletList"),
    apply: (c) => c.clearNodes().toggleBulletList(),
  },
  {
    id: "orderedList",
    label: (t) => t("webWiki.nummerierteListe"),
    keys: "Mod-Shift-7",
    glyph: "1.",
    active: (e) => e.isActive("orderedList"),
    apply: (c) => c.clearNodes().toggleOrderedList(),
  },
  {
    id: "taskList",
    label: (t) => t("webWiki.checkliste"),
    keys: "Mod-Shift-9",
    glyph: "☐",
    active: (e) => e.isActive("taskList"),
    apply: (c) => c.clearNodes().toggleTaskList(),
  },
  {
    id: "blockquote",
    label: (t) => t("webWiki.zitat"),
    keys: "Mod-Shift-b",
    glyph: "❝",
    active: (e) => e.isActive("blockquote"),
    apply: (c) => c.clearNodes().toggleBlockquote(),
  },
  {
    id: "codeBlock",
    label: (t) => t("webWiki.codeBlock"),
    keys: "Mod-Alt-c",
    glyph: "{}",
    active: (e) => e.isActive("codeBlock"),
    apply: (c) => c.clearNodes().toggleCodeBlock(),
  },
];

/** The current block type, for the "Text ▾" button. */
export function currentBlock(editor: Editor) {
  return blockTypes.find((type) => type.active(editor)) ?? blockTypes[0];
}

/** `Mod-Shift-8` as key caps for this platform (`⌘ ⇧ 8` / `Ctrl Shift 8`). */
export function keyCaps(keys: string, mac: boolean) {
  const names: Record<string, [string, string]> = {
    Mod: ["⌘", "Ctrl"],
    Shift: ["⇧", "Shift"],
    Alt: ["⌥", "Alt"],
  };
  return keys
    .split("-")
    .map((part) => names[part]?.[mac ? 0 : 1] ?? part.toUpperCase());
}
