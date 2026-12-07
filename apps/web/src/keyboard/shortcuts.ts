/**
 * The one list of keyboard shortcuts. Handlers, the `?` overlay, the command
 * palette and menu hints all read from here, so a key is defined once.
 *
 * `keys` uses tinykeys syntax: `"g h"` is a sequence, `"$mod+k"` is Ctrl/⌘+K,
 * `"[Shift]+?"` tolerates Shift (needed for symbols on German and US layouts).
 */
export type ShortcutDef = {
  keys: readonly string[];
  label: string;
  group: "Allgemein" | "Navigation" | "Liste" | "Aufgabe";
  /** Also fires while typing in an input. */
  inInputs?: boolean;
  /** Fires repeatedly while the key is held. */
  repeat?: boolean;
};

export const shortcuts = {
  palette: {
    keys: ["$mod+k"],
    label: "Befehle und Suche",
    group: "Allgemein",
    inInputs: true,
  },
  newTask: { keys: ["c"], label: "Neue Aufgabe", group: "Allgemein" },
  search: { keys: ["[Shift]+/"], label: "Suchen", group: "Allgemein" },
  help: { keys: ["[Shift]+?"], label: "Tastenkürzel", group: "Allgemein" },
  undo: { keys: ["z"], label: "Rückgängig", group: "Allgemein" },
  rail: { keys: ["["], label: "Seitenleiste ein/aus", group: "Allgemein" },
  close: {
    keys: ["Escape"],
    label: "Schließen",
    group: "Allgemein",
    inInputs: true,
  },

  "nav.heute": { keys: ["g h"], label: "Heute", group: "Navigation" },
  "nav.inbox": { keys: ["g i"], label: "Inbox", group: "Navigation" },
  "nav.backlog": { keys: ["g b"], label: "Backlog", group: "Navigation" },
  "nav.projekte": { keys: ["g p"], label: "Projekte", group: "Navigation" },
  "nav.alle": { keys: ["g a"], label: "Alle", group: "Navigation" },
  "nav.team": { keys: ["g t"], label: "Team", group: "Navigation" },
  "nav.wiki": { keys: ["g w"], label: "Wiki", group: "Navigation" },
  "nav.verlauf": { keys: ["g v"], label: "Verlauf", group: "Navigation" },

  "list.down": {
    keys: ["j", "ArrowDown"],
    label: "Nächste Aufgabe",
    group: "Liste",
    repeat: true,
  },
  "list.up": {
    keys: ["k", "ArrowUp"],
    label: "Vorige Aufgabe",
    group: "Liste",
    repeat: true,
  },
  "list.open": { keys: ["Enter"], label: "Öffnen", group: "Liste" },

  "task.done": { keys: ["x"], label: "Erledigt", group: "Aufgabe" },
  "task.start": { keys: ["s"], label: "Starten", group: "Aufgabe" },
  "task.backlog": { keys: ["b"], label: "In den Backlog", group: "Aufgabe" },
  "task.assign": { keys: ["a"], label: "Zuweisen", group: "Aufgabe" },
  "task.priority": { keys: ["p"], label: "Priorität", group: "Aufgabe" },
  "task.project": { keys: ["[Shift]+#"], label: "Projekt", group: "Aufgabe" },
  "task.answer": {
    keys: ["1", "2", "3", "4"],
    label: "Antwortoption wählen",
    group: "Aufgabe",
  },
} as const satisfies Record<string, ShortcutDef>;

export type ShortcutId = keyof typeof shortcuts;

const names: Record<string, string> = {
  ArrowDown: "↓",
  ArrowUp: "↑",
  Enter: "Enter",
  Escape: "Esc",
};

/** Key caps for display, e.g. `[["G", "H"]]` or `[["⌘", "K"]]`. */
export function keyCaps(id: ShortcutId, mac: boolean): string[][] {
  return shortcuts[id].keys.map((binding) =>
    binding.split(" ").map((press) => {
      const parts = press.split(/(?<=\w|\])\+/);
      const key = parts.pop() ?? "";
      const mods = parts
        .filter((part) => !part.startsWith("["))
        .map((part) => (part === "$mod" ? (mac ? "⌘" : "Ctrl") : part));
      const cap = names[key] ?? (key.length === 1 ? key.toUpperCase() : key);
      return [...mods, cap].join(mac ? "" : "+");
    }),
  );
}
