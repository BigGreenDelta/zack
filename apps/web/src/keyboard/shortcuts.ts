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
  group:
    | "Allgemein"
    | "Navigation"
    | "Liste"
    | "Aufgabe"
    | "Inbox"
    | "Wiki"
    | "Projekte und Agents";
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
  "idea.new": { keys: ["i"], label: "Idee festhalten", group: "Allgemein" },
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

  "time.toggle": {
    keys: ["Shift+T"],
    label: "Timer starten oder stoppen",
    group: "Allgemein",
  },
  "nav.zeit": { keys: ["g z"], label: "Zeit", group: "Navigation" },
  "nav.heute": { keys: ["g h"], label: "Heute", group: "Navigation" },
  "nav.inbox": { keys: ["g i"], label: "Inbox", group: "Navigation" },
  "nav.pinnwand": { keys: ["g n"], label: "Pinnwand", group: "Navigation" },
  "nav.backlog": { keys: ["g b"], label: "Backlog", group: "Navigation" },
  "nav.projekte": { keys: ["g p"], label: "Projekte", group: "Navigation" },
  "nav.asse": { keys: ["g s"], label: "Asse", group: "Navigation" },
  "nav.alle": { keys: ["g a"], label: "Alle", group: "Navigation" },
  "nav.ideen": { keys: ["g d"], label: "Ideen", group: "Navigation" },
  "nav.team": { keys: ["g t"], label: "Team", group: "Navigation" },
  "nav.wiki": { keys: ["g w"], label: "Wiki", group: "Navigation" },
  "nav.verlauf": { keys: ["g v"], label: "Verlauf", group: "Navigation" },
  "nav.agents": { keys: ["g k"], label: "Agents", group: "Navigation" },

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
  "list.left": { keys: ["ArrowLeft"], label: "Vorige Spalte", group: "Liste" },
  "list.right": {
    keys: ["ArrowRight"],
    label: "Nächste Spalte",
    group: "Liste",
  },

  "task.done": { keys: ["x"], label: "Erledigt", group: "Aufgabe" },
  "task.start": { keys: ["s"], label: "Starten", group: "Aufgabe" },
  "task.backlog": { keys: ["b"], label: "In den Backlog", group: "Aufgabe" },
  "task.assign": { keys: ["a"], label: "Zuweisen", group: "Aufgabe" },
  "task.priority": { keys: ["p"], label: "Priorität", group: "Aufgabe" },
  "task.project": { keys: ["[Shift]+#"], label: "Projekt", group: "Aufgabe" },
  "task.today": { keys: ["h"], label: "In Heute holen", group: "Aufgabe" },
  "task.extend": { keys: ["v"], label: "Verlängern", group: "Aufgabe" },
  "task.drop": { keys: ["w"], label: "Weg damit", group: "Aufgabe" },
  "task.moveLeft": {
    keys: ["Shift+ArrowLeft"],
    label: "In vorige Spalte",
    group: "Aufgabe",
  },
  "task.moveRight": {
    keys: ["Shift+ArrowRight"],
    label: "In nächste Spalte",
    group: "Aufgabe",
  },
  "task.answer": {
    keys: ["1", "2", "3", "4"],
    label: "Antwortoption wählen",
    group: "Aufgabe",
  },

  "inbox.option": {
    keys: ["1", "2", "3", "4"],
    label: "Option wählen",
    group: "Inbox",
  },
  "inbox.right": {
    keys: ["ArrowRight"],
    label: "Ja: die zustimmende oder empfohlene Option",
    group: "Inbox",
  },
  "inbox.left": {
    keys: ["ArrowLeft"],
    label: "Nein oder nicht jetzt",
    group: "Inbox",
  },
  "inbox.next": {
    keys: ["ArrowDown", "j"],
    label: "Weiter: Karte nach hinten",
    group: "Inbox",
  },
  "inbox.prev": {
    keys: ["ArrowUp", "k"],
    label: "Zurück zur vorigen Karte",
    group: "Inbox",
  },
  "inbox.reply": {
    keys: ["r"],
    label: "Mit eigenem Text antworten",
    group: "Inbox",
  },
  "inbox.detail": {
    keys: ["Enter", "d"],
    label: "Empfohlene Antwort · sonst Details in der Karte",
    group: "Inbox",
  },
  "inbox.open": { keys: ["o"], label: "Aufgabe öffnen", group: "Inbox" },

  "alle.list": { keys: ["g l"], label: "Alle: Liste", group: "Navigation" },
  "alle.board": { keys: ["g o"], label: "Alle: Board", group: "Navigation" },
  "alle.table": { keys: ["g e"], label: "Alle: Tabelle", group: "Navigation" },
  "alle.graph": { keys: ["g r"], label: "Alle: Graph", group: "Navigation" },
  "agent.new": {
    keys: ["n"],
    label: "Neuer Agent (auf Agents)",
    group: "Projekte und Agents",
  },

  "project.new": {
    keys: ["Shift+N"],
    label: "Neues Projekt (auf Projekte)",
    group: "Projekte und Agents",
  },
  "project.tab": {
    keys: ["1", "2", "3"],
    label: "Aufgaben, Timeline, Graph",
    group: "Liste",
  },
  "timeline.zoomIn": {
    keys: ["[Shift]++", "="],
    label: "Timeline genauer",
    group: "Liste",
  },
  "timeline.zoomOut": { keys: ["-"], label: "Timeline gröber", group: "Liste" },

  transcript: {
    keys: ["t"],
    label: "Transkript ablegen",
    group: "Allgemein",
  },
  "wiki.new": {
    keys: ["n"],
    label: "Neues Dokument (im Wiki)",
    group: "Wiki",
  },
  "wiki.save": {
    keys: ["$mod+s"],
    label: "Jetzt speichern",
    group: "Wiki",
    inInputs: true,
  },
  "wiki.move": {
    keys: [
      "$mod+Shift+ArrowUp",
      "$mod+Shift+ArrowDown",
      "$mod+Shift+ArrowRight",
      "$mod+Shift+ArrowLeft",
    ],
    label: "Dokument verschieben, ein- oder ausrücken",
    group: "Wiki",
  },
} as const satisfies Record<string, ShortcutDef>;

export const alleViews = ["list", "board", "table", "graph"] as const;
export type AlleView = (typeof alleViews)[number];

export type ShortcutId = keyof typeof shortcuts;

const names: Record<string, string> = {
  ArrowDown: "↓",
  ArrowUp: "↑",
  ArrowLeft: "←",
  ArrowRight: "→",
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
