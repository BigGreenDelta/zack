// Short German labels for progress lines and buttons.
const statusName: Record<string, string> = {
  draft: "Entwurf",
  backlog: "Backlog",
  todo: "To-do",
  doing: "in Arbeit",
  review: "zur Freigabe",
  done: "erledigt",
  trash: "Papierkorb",
};

const reading: Record<string, string> = {
  prime: "Lese deinen Stand",
  search: "Suche",
  me: "Lese dein Profil",
  "actor.list": "Lese das Team",
  "task.get": "Lese Aufgabe",
  "task.list": "Lese Aufgaben",
  "task.links": "Lese Abhängigkeiten",
  "task.tags": "Lese Tags",
  "task.next": "Suche nächste Aufgabe",
  "comment.list": "Lese Kommentare",
  "inbox.list": "Lese Posteingang",
  "project.list": "Lese Projekte",
  "project.get": "Lese Projekt",
  "timeline.list": "Lese Timeline",
  "doc.list": "Lese Wiki",
  "doc.get": "Lese Wiki-Seite",
  "doc.history": "Lese Wiki-Verlauf",
  "source.list": "Lese Quellen",
  "source.get": "Lese Quelle",
  "history.list": "Lese Verlauf",
};

const ref = (value: unknown) =>
  value === undefined || value === null
    ? ""
    : `Z-${String(value).replace(/^z-/i, "")}`;
const clip = (value: unknown, max = 60) => {
  const text = String(value ?? "")
    .replace(/\s+/g, " ")
    .trim();
  return Array.from(text).length > max
    ? `${Array.from(text)
        .slice(0, max - 1)
        .join("")}…`
    : text;
};

export function describeOp(name: string, input: Record<string, unknown>) {
  const id = ref(input.id);
  switch (name) {
    case "task.create":
      return `Aufgabe anlegen: ${clip(input.title)}${input.assignee ? ` (@${input.assignee})` : ""}`;
    case "task.update":
      return `${id} ändern`;
    case "task.status":
      return `${id} → ${statusName[String(input.status)] ?? input.status}`;
    case "task.claim":
      return `${id} übernehmen`;
    case "task.assign":
      return input.assignee
        ? `${id} an @${input.assignee}`
        : `${id} Zuweisung entfernen`;
    case "task.decline":
      return `${id} zurückgeben`;
    case "task.block":
      return `${id} blockiert: ${clip(input.text, 40)}`;
    case "task.unblock":
      return `${id} Blocker lösen`;
    case "file.transcribe":
      return "Aufnahme in Text umwandeln";
    case "task.answer":
      return `${id} beantworten: ${clip(input.answer, 40)}`;
    case "task.approve":
      return `${id} freigeben`;
    case "task.reject":
      return `${id} ablehnen`;
    case "task.extend":
      return `${id} um 7 Tage verlängern`;
    case "todo.plan":
      return input.on
        ? `${id} für ${input.on} einplanen`
        : `${id} Tagesplanung entfernen`;
    case "task.restore":
      return `${id} wiederherstellen`;
    case "task.link":
      return `${id} mit ${ref(input.to)} verknüpfen`;
    case "task.unlink":
      return `Verknüpfung ${id} – ${ref(input.to)} lösen`;
    case "comment.add":
      return `Kommentar an ${id}: ${clip(input.text, 40)}`;
    case "suggestion.apply":
      return "Vorschlag übernehmen";
    case "suggestion.dismiss":
      return "Vorschlag verwerfen";
    case "inbox.clear":
      return "Posteingang aufräumen";
    case "project.status":
      return `Projektstand ${input.slug ?? input.project ?? ""}`.trim();
    case "timeline.add":
      return `Timeline: ${clip(input.title)}`;
    case "history.revert":
      return "Änderung rückgängig machen";
    case "doc.create":
    case "doc.update":
    case "doc.edit":
      return `Wiki-Seite ${input.slug ?? clip(input.title)} schreiben`;
    case "doc.archive":
      return `Wiki-Seite ${input.slug ?? ""} archivieren`.trim();
    case "project.archive":
      return `Projekt ${input.slug ?? ""} archivieren`.trim();
    case "project.restore":
      return `Projekt ${input.slug ?? ""} wiederherstellen`.trim();
  }
  if (reading[name]) {
    const detail =
      name === "search"
        ? clip(input.query, 40)
        : name === "task.get"
          ? id
          : name === "task.list" && input.assignee
            ? `@${input.assignee}`
            : name === "task.list" && input.project
              ? String(input.project)
              : "";
    return detail ? `${reading[name]}: ${detail}` : reading[name];
  }
  return name;
}

const fieldName: Record<string, string> = {
  title: "Titel",
  body: "Beschreibung",
  bodyMd: "Inhalt",
  text: "Text",
  note: "Nachweis",
  answer: "Antwort",
  reason: "Grund",
  assignee: "Zuständig",
  status: "Status",
  priority: "Priorität",
  weight: "Gewicht",
  dueOn: "Fällig",
  on: "Geplant für",
  project: "Projekt",
  side: "Seite",
  tags: "Tags",
  options: "Optionen",
  to: "Mit",
  kind: "Art",
  level: "Ebene",
  at: "Zeitpunkt",
  slug: "Seite",
  parent: "Unter",
  focus: "Fokus",
  tier: "Stufe",
  statusText: "Stand",
  name: "Name",
  find: "Suche",
  replace: "Ersetze durch",
};

/**
 * The stored target and every value a click would write, one line each, so a
 * person approves what will actually run. `full`: some value is shortened or
 * its line breaks and spacing are not shown; approval then goes through the
 * view of the complete stored input. `large`: even that view cannot hold it;
 * the card links to `target` in Zack and offers no approval in Slack.
 */
export function describeChanges(name: string, input: Record<string, unknown>) {
  const lines: string[] = [];
  let full = false;
  // The complete view: a heading, then per value a label and 2,900-character parts.
  let viewBlocks = 1;
  for (const value of Object.values(input)) {
    if (value === undefined) continue;
    const text =
      typeof value === "string" ? value : JSON.stringify(value, null, 2);
    viewBlocks += 1 + Math.max(1, Math.ceil(Array.from(text).length / 2_900));
  }
  const large = viewBlocks > 99;
  const target =
    name.startsWith("task.") && input.id !== undefined
      ? `task:${String(input.id).replace(/^z-/i, "")}`
      : name.startsWith("doc.") && typeof input.slug === "string"
        ? `doc:${input.slug}`
        : undefined;
  if (input.id !== undefined && name !== "history.revert")
    lines.push(`Ziel: ${ref(input.id)}`);
  for (const [key, value] of Object.entries(input)) {
    if (key === "id" || value === undefined) continue;
    const label = fieldName[key] ?? key;
    const raw =
      value === null
        ? "(leer)"
        : key === "status"
          ? (statusName[String(value)] ?? String(value))
          : key === "to"
            ? ref(value)
            : typeof value === "string"
              ? value
              : JSON.stringify(value);
    const shown = clip(raw, 160);
    if (shown !== raw) full = true;
    lines.push(`${label}: ${shown}`);
  }
  return {
    detail: lines.join("\n"),
    ...(full || large ? { full: true } : {}),
    ...(large ? { large: true } : {}),
    ...(target ? { target } : {}),
  };
}

export { statusName };
