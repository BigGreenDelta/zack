import type { OpOutput } from "@zack/core";
import { areaDefinitions } from "@zack/core/area-definitions";
import { formatClock, type Language, t } from "@zack/i18n";
import {
  type Actor,
  type Project,
  priorityLabel,
  sideLabel,
  statusLabel,
  taskId,
  weightLabel,
} from "../tasks/model";

export type HistoryEvent = OpOutput<"history.list">[number];
type Snapshot = Record<string, unknown>;

/** Where a click on an entry leads. */
export type Target =
  | { to: "task"; num: number }
  | { to: "doc"; slug: string }
  | { to: "project"; slug: string; timeline?: boolean }
  | { to: "idea"; num: number };

export type Description = {
  /** What happened, after the actor's name: "hat Z-12 erledigt". */
  text: string;
  /** One quiet line of context, e.g. the task title. */
  detail?: string;
  target?: Target;
};

export type Lookup = {
  task: (id: unknown) => { num: number; title: string } | undefined;
  project: (id: unknown) => Project | undefined;
  actor: (id: unknown) => Actor | undefined;
  idea?: (id: unknown) => { num: number; title: string } | undefined;
  /** An earlier event in the loaded feed, for "rückgängig gemacht". */
  event: (id: string) => HistoryEvent | undefined;
  /** The viewer's person: only their own personal keys are "deine". */
  me?: string;
  language?: Language;
};

const str = (value: unknown) => (typeof value === "string" ? value : "");
const quote = (value: unknown) => `„${str(value)}“`;

const dateFormat = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "long",
  year: "numeric",
});

/** First non-empty line of a note or observation, quoted for scannable feeds. */
export function excerpt(value: unknown, max = 96): string | undefined {
  const line = str(value)
    .split(/\r?\n/)
    .map((part) => part.trim())
    .find(Boolean);
  if (!line) return undefined;
  const compact = line.replace(/\s+/g, " ");
  const short =
    compact.length > max ? `${compact.slice(0, max - 1).trimEnd()}…` : compact;
  return `„${short}“`;
}

function joinDetail(...parts: Array<string | undefined | null | false>) {
  const clean = parts.filter((part): part is string => Boolean(part));
  return clean.length ? clean.join(" · ") : undefined;
}

const statusVerb: Record<string, string> = {
  done: "erledigt",
  doing: "gestartet",
  todo: "auf Offen gesetzt",
  backlog: "in den Backlog gelegt",
  review: "zur Freigabe geschickt",
  trash: "in den Papierkorb gelegt",
  draft: "zum Entwurf gemacht",
};

const entityLabel: Record<string, string> = {
  task: "eine Aufgabe",
  comment: "einen Kommentar",
  project: "ein Projekt",
  doc: "eine Wiki-Seite",
  timeline: "einen Timeline-Eintrag",
  actor: "ein Profil",
  source: "eine Quelle",
  task_link: "eine Verknüpfung",
  inbox_item: "einen Inbox-Eintrag",
  api_token: "einen Token",
  agent_run: "einen Agent-Lauf",
  file: "eine Datei",
  idea: "eine Idee",
  assumption: "eine Annahme",
  experiment: "ein Experiment",
  evidence: "einen Beleg",
  playbook: "eine Vorlage",
  idea_vote: "eine Stimme",
  idea_rating: "eine Bewertung",
  idea_round: "eine Abstimmung",
  idea_round_vote: "eine verdeckte Stimme",
  idea_comment: "einen Ideen-Kommentar",
  asset: "ein Ass",
  asset_metric: "eine Kennzahl",
  portfolio_link: "eine Verbindung",
  portfolio_suggestion: "einen Asse-Vorschlag",
  win: "einen Erfolg",
  routine: "eine Routine",
  routine_run: "einen Routinendurchlauf",
  invitation: "eine Einladung",
  meeting: "ein Meeting",
  meeting_proposal: "einen Meeting-Vorschlag",
  meeting_series: "eine Meeting-Reihe",
  meeting_connection: "eine Meeting-Verbindung",
};

function changedKeys(before: Snapshot | null, after: Snapshot | null) {
  if (!before || !after) return [];
  return Object.keys(after).filter(
    (key) =>
      key !== "updatedAt" &&
      JSON.stringify(before[key]) !== JSON.stringify(after[key]),
  );
}

/**
 * A one-line German summary of an audit event. The server's summaries are
 * English and describe the operation, not the change; this reads the event
 * type and the before/after snapshots instead.
 */
export function describe(event: HistoryEvent, lookup: Lookup): Description {
  const before = event.before as Snapshot | null;
  const after = event.after as Snapshot | null;
  const row = after ?? before ?? {};

  const taskTarget = (): Description["target"] => {
    const num = typeof row.num === "number" ? row.num : undefined;
    return num ? { to: "task", num } : undefined;
  };
  const ref = typeof row.num === "number" ? taskId(row.num) : "eine Aufgabe";
  const task = (text: string, detail = str(row.title)): Description => ({
    text,
    detail: detail || undefined,
    target: taskTarget(),
  });
  const viaTask = (id: unknown, text: (ref: string) => string): Description => {
    const linked = lookup.task(id);
    return {
      text: text(linked ? taskId(linked.num) : "einer Aufgabe"),
      detail: linked?.title,
      target: linked ? { to: "task", num: linked.num } : undefined,
    };
  };
  const projectRow = (): Project | undefined =>
    lookup.project(row.id) ??
    (typeof row.slug === "string"
      ? ({ slug: row.slug, name: str(row.name) } as Project)
      : undefined);

  if (event.keys) return describeKey(event, event.keys, lookup);
  if (event.entity === "workspace_settings")
    return { text: "hat die Sprache des Workspaces geändert" };
  if (
    event.entity === "workspace_area" &&
    typeof row.area === "string" &&
    Object.hasOwn(areaDefinitions, row.area)
  ) {
    const area = areaDefinitions[row.area as keyof typeof areaDefinitions];
    return {
      text: `hat ${area.name} ${row.enabled ? "eingeschaltet" : "ausgeschaltet"}`,
    };
  }

  switch (event.op) {
    case "task.create":
      return task(
        str(row.status) === "draft"
          ? `hat ${ref} als Entwurf vorgeschlagen`
          : `hat ${ref} angelegt`,
      );
    case "task.status":
      return task(`hat ${ref} ${statusVerb[str(after?.status)] ?? "geändert"}`);
    // What the owner accepted from a meeting: the task, note or decision,
    // never the meeting (its own records are its owner's).
    case "meeting.accept":
      if (event.entity === "task")
        return task(`hat ${ref} aus einem Meeting angelegt`);
      if (event.entity === "meeting_proposal")
        return { text: "hat Vorschläge aus einem Meeting angenommen" };
      return { text: "hat etwas aus einem Meeting übernommen" };
    case "meeting.file":
      return row.sharedAt
        ? {
            text: "hat ein Meeting mit dem Team geteilt",
            detail: str(row.title),
          }
        : {
            text: "hat ein Meeting einem Projekt zugeordnet",
            detail: str(row.title),
          };
    case "task.claim":
      return task(`hat ${ref} übernommen`);
    case "sweep": {
      const moved: Record<string, string> = {
        backlog: `${ref} ist von selbst in den Backlog gerutscht`,
        todo: `${ref} ist wieder fällig und zurück in Heute`,
        trash: `${ref} ist von selbst im Papierkorb gelandet`,
      };
      return task(moved[str(after?.status)] ?? `${ref} wurde aufgeräumt`);
    }
    case "task.update": {
      if (event.entity === "comment") {
        const base = viaTask(
          row.taskId,
          (r) => `hat eine Änderung an ${r} vorgeschlagen`,
        );
        return {
          ...base,
          detail: joinDetail(excerpt(row.body), base.detail),
        };
      }
      const keys = changedKeys(before, after);
      if (keys.includes("priority"))
        return task(
          `hat die Priorität von ${ref} auf ${priorityLabel[after?.priority as keyof typeof priorityLabel] ?? "–"} gesetzt`,
        );
      if (keys.includes("weight"))
        return task(
          `hat das Gewicht von ${ref} auf ${weightLabel[after?.weight as keyof typeof weightLabel] ?? "–"} gesetzt`,
        );
      if (keys.includes("title")) return task(`hat ${ref} umbenannt`);
      if (keys.includes("body"))
        return task(`hat die Beschreibung von ${ref} geändert`);
      if (keys.includes("projectId"))
        return task(`hat ${ref} in ein anderes Projekt verschoben`);
      if (keys.includes("side"))
        return task(
          `hat ${ref} zu ${sideLabel[after?.side as keyof typeof sideLabel] ?? "keiner Seite"} verschoben`,
        );
      if (keys.includes("dueOn"))
        return task(`hat die Fälligkeit von ${ref} geändert`);
      if (keys.includes("options"))
        return task(`hat die Antwortoptionen von ${ref} geändert`);
      return task(`hat ${ref} bearbeitet`);
    }
    case "task.assign": {
      const assignee = lookup.actor(after?.assigneeId);
      return task(
        assignee
          ? `hat ${ref} an ${assignee.kind === "agent" ? assignee.handle : assignee.name} gegeben`
          : `hat die Zuweisung von ${ref} entfernt`,
      );
    }
    case "todo.plan": {
      const on = str(after?.plannedOn);
      return task(
        on
          ? `hat ${ref} für den ${dateFormat.format(new Date(`${on}T12:00:00`))} eingeplant`
          : `hat ${ref} aus der Tagesplanung genommen`,
      );
    }
    case "task.block":
      return task(
        `hat ${ref} blockiert`,
        joinDetail(excerpt(after?.blocker), str(row.title)),
      );
    case "task.unblock":
      return task(`hat den Blocker von ${ref} aufgehoben`);
    case "task.answer":
      return task(
        `hat ${ref} beantwortet`,
        joinDetail(excerpt(after?.answer), str(row.title)),
      );
    case "task.approve":
      return task(`hat ${ref} freigegeben`);
    case "task.reject":
      return task(
        str(before?.status) === "draft"
          ? `hat den Entwurf ${ref} verworfen`
          : `hat ${ref} zurückgegeben`,
      );
    case "task.decline":
      return task(`hat ${ref} zurückgegeben`);
    case "task.extend":
      return task(`hat ${ref} um 7 Tage verlängert`);
    case "task.restore":
      return task(`hat ${ref} aus dem Papierkorb geholt`);
    case "task.link":
    case "task.unlink": {
      const from = lookup.task(row.fromId);
      const to = lookup.task(row.toId);
      const a = from ? taskId(from.num) : "eine Aufgabe";
      const b = to ? taskId(to.num) : "eine andere";
      const removed = event.op === "task.unlink";
      const text =
        row.kind === "blocks"
          ? removed
            ? `hat aufgehoben, dass ${a} ${b} blockiert`
            : `hat festgehalten, dass ${a} ${b} blockiert`
          : removed
            ? `hat die Verknüpfung von ${a} und ${b} entfernt`
            : `hat ${a} mit ${b} verknüpft`;
      return {
        text,
        detail: from && to ? `${from.title} · ${to.title}` : undefined,
        target: from ? { to: "task", num: from.num } : undefined,
      };
    }
    case "comment.add": {
      const base = viaTask(row.taskId, (r) => `hat ${r} kommentiert`);
      return {
        ...base,
        detail: joinDetail(excerpt(row.body), base.detail),
      };
    }
    case "suggestion.apply":
      if (
        ["asset", "win", "routine", "portfolio_suggestion"].includes(
          event.entity,
        )
      )
        return {
          text:
            event.entity === "win" && !before
              ? "hat einen vorgeschlagenen Erfolg übernommen"
              : "hat einen Asse-Vorschlag übernommen",
          detail: str(row.title ?? row.sentence),
        };
      return viaTask(
        row.taskId,
        (r) => `hat einen Vorschlag zu ${r} übernommen`,
      );
    case "suggestion.dismiss":
      if (event.entity === "portfolio_suggestion")
        return {
          text: "hat einen Asse-Vorschlag verworfen",
          detail: str(row.title),
        };
      return viaTask(
        row.taskId,
        (r) => `hat einen Vorschlag zu ${r} verworfen`,
      );
    case "asset.create":
      return { text: "hat ein Ass angelegt", detail: str(row.title) };
    case "asset.archive":
      return { text: "hat ein Ass archiviert", detail: str(row.title) };
    case "asset.rate":
      return { text: "hat ein Ass bewertet", detail: str(row.title) };
    case "asset.metric":
      return {
        text: "hat eine Kennzahl eingetragen",
        detail: `${str(row.label)} · ${row.value}`,
      };
    case "asset.update":
    case "win.update":
    case "routine.update":
      return {
        text:
          event.entity === "portfolio_suggestion"
            ? "hat eine Änderung vorgeschlagen"
            : `hat ${entityLabel[event.entity]} bearbeitet`,
        detail: str(row.title ?? row.sentence),
      };
    case "link.add":
      return { text: "hat eine Verbindung angelegt", detail: str(row.label) };
    case "link.remove":
      return { text: "hat eine Verbindung entfernt", detail: str(row.label) };
    case "win.add":
      return {
        text: "hat einen Erfolg festgehalten",
        detail: str(row.sentence),
      };
    case "win.remove":
      return { text: "hat einen Erfolg entfernt", detail: str(row.sentence) };
    case "routine.create":
      return { text: "hat eine Routine angelegt", detail: str(row.title) };
    case "routine.pause":
      return { text: "hat eine Routine pausiert", detail: str(row.title) };
    case "routine.resume":
      return { text: "hat eine Routine fortgesetzt", detail: str(row.title) };
    case "routine.remove":
      return { text: "hat eine Routine entfernt", detail: str(row.title) };
    case "routine.run":
      return event.entity === "task"
        ? task(`hat ${ref} aus einer Routine erstellt`)
        : { text: "hat einen Routinenlauf übersprungen" };
    case "run.start":
    case "run.heartbeat":
    case "run.finish":
    case "run.cancel": {
      const id = event.entity === "task" ? row.id : row.taskId;
      const text: Record<string, string> = {
        "run.start": "hat die Arbeit an",
        "run.heartbeat": "arbeitet weiter an",
        "run.finish": "hat die Arbeit an",
        "run.cancel": "hat den Abbruch der Arbeit an",
      };
      const end: Record<string, string> = {
        "run.start": " begonnen",
        "run.heartbeat": "",
        "run.finish": " beendet",
        "run.cancel": " angefordert",
      };
      const base = viaTask(id, (r) => `${text[event.op]} ${r}${end[event.op]}`);
      const runNote =
        event.op === "run.finish"
          ? (excerpt(after?.evidence) ??
            (Array.isArray(after?.bullets)
              ? excerpt(after.bullets[0])
              : undefined))
          : undefined;
      return {
        ...base,
        detail: joinDetail(runNote, base.detail),
      };
    }
    case "push.subscribe":
      return { text: "hat Benachrichtigungen für ein Gerät aktiviert" };
    case "push.unsubscribe":
      return { text: "hat Benachrichtigungen für ein Gerät ausgeschaltet" };
    case "inbox.clear":
      return viaTask(row.taskId, (r) => `hat ${r} in der Inbox erledigt`);
    case "project.create":
    case "project.update":
    case "project.status":
    case "project.archive": {
      const project = projectRow();
      const name = str(row.name) || project?.name || "ein Projekt";
      const target: Target | undefined = project
        ? { to: "project", slug: project.slug }
        : undefined;
      if (event.op === "project.create")
        return { text: `hat das Projekt ${name} angelegt`, target };
      if (event.op === "project.archive")
        return { text: `hat das Projekt ${name} archiviert`, target };
      if (event.op === "project.status")
        return {
          text: `hat den Stand von ${name} aktualisiert`,
          detail: str(after?.statusText) || undefined,
          target,
        };
      const keys = changedKeys(before, after);
      if (keys.includes("focus"))
        return {
          text: after?.focus
            ? `hat den Fokus von ${name} auf ${sideLabel[after.focus as keyof typeof sideLabel]} gesetzt`
            : `hat den Fokus von ${name} aufgehoben`,
          target,
        };
      if (keys.includes("name"))
        return {
          text: `hat ${str(before?.name)} in ${name} umbenannt`,
          target,
        };
      return { text: `hat das Projekt ${name} geändert`, target };
    }
    case "doc.pin":
      return {
        text: after
          ? "hat eine Wiki-Seite angeheftet"
          : "hat eine Wiki-Seite vom Anheften gelöst",
      };
    case "timeline.add":
    case "timeline.remove": {
      const project = lookup.project(row.projectId);
      return {
        text:
          event.op === "timeline.add"
            ? `hat ${quote(row.title)} in die Timeline${project ? ` von ${project.name}` : ""} eingetragen`
            : `hat ${quote(row.title)} aus der Timeline${project ? ` von ${project.name}` : ""} entfernt`,
        target: project
          ? { to: "project", slug: project.slug, timeline: true }
          : undefined,
      };
    }
    case "doc.create":
    case "doc.update":
    case "doc.edit":
    case "doc.move":
    case "doc.archive":
    case "doc.restore": {
      const title = quote(row.title);
      const verbs: Record<string, string> = {
        "doc.create": `hat die Seite ${title} angelegt`,
        "doc.update": `hat ${title} bearbeitet`,
        "doc.edit": `hat ${title} bearbeitet`,
        "doc.move": `hat ${title} verschoben`,
        "doc.archive": `hat ${title} archiviert`,
        "doc.restore": `hat eine frühere Fassung von ${title} wiederhergestellt`,
      };
      return {
        text: verbs[event.op] ?? `hat ${title} geändert`,
        target:
          typeof row.slug === "string" && event.op !== "doc.archive"
            ? { to: "doc", slug: row.slug }
            : undefined,
      };
    }
    case "source.ingest":
      return { text: `hat ${quote(row.title)} als Quelle erfasst` };
    case "source.retry":
      return { text: `hat ${quote(row.title)} noch einmal auswerten lassen` };
    case "idea.create":
    case "idea.update":
    case "idea.stage":
    case "idea.decide":
    case "idea.reopen":
    case "idea.archive":
    case "idea.approve":
    case "idea.reject":
    case "idea.promote": {
      const num = typeof row.num === "number" ? row.num : undefined;
      const iRef = num ? `I-${num}` : "eine Idee";
      const target: Target | undefined = num ? { to: "idea", num } : undefined;
      const verbs: Record<string, string> = {
        "idea.create": `hat Idee ${iRef} festgehalten`,
        "idea.update": `hat Idee ${iRef} bearbeitet`,
        "idea.stage": `hat Idee ${iRef} verschoben`,
        "idea.decide": `hat Idee ${iRef} entschieden`,
        "idea.reopen": `hat Idee ${iRef} wieder geöffnet`,
        "idea.archive": `hat Idee ${iRef} archiviert`,
        "idea.approve": `hat Idee ${iRef} freigegeben`,
        "idea.reject": `hat Ideen-Vorschlag ${iRef} verworfen`,
        "idea.promote": `hat Idee ${iRef} übernommen`,
      };
      return {
        text: verbs[event.op] ?? `hat ${iRef} geändert`,
        detail: str(row.title) || undefined,
        target,
      };
    }
    case "experiment.create":
    case "experiment.start":
    case "experiment.update":
    case "experiment.conclude":
      return {
        text:
          event.op === "experiment.start"
            ? `hat Experiment ${quote(row.title)} gestartet`
            : event.op === "experiment.conclude"
              ? `hat Experiment ${quote(row.title)} ausgewertet`
              : `hat Experiment ${quote(row.title)} bearbeitet`,
        detail: str(row.result) || str(row.hypothesis) || undefined,
      };
    case "evidence.add":
    case "evidence.update":
    case "evidence.remove": {
      const idea = lookup.idea?.(row.ideaId);
      const iRef = idea ? `I-${idea.num}` : undefined;
      const strength = row.strength === "einsatz" ? "Einsatz" : "Meinung";
      const source = str(row.sourceLabel).trim();
      const value = str(row.value).trim();
      const snippet = excerpt(row.text);
      const verb =
        event.op === "evidence.update"
          ? iRef
            ? `hat einen Beleg zu ${iRef} aktualisiert`
            : "hat einen Beleg aktualisiert"
          : event.op === "evidence.remove"
            ? iRef
              ? `hat einen Beleg zu ${iRef} entfernt`
              : "hat einen Beleg entfernt"
            : iRef
              ? `hat einen Beleg (${strength}) zu ${iRef} festgehalten`
              : source
                ? `hat einen Beleg (${strength}) aus ${quote(source)} festgehalten`
                : `hat einen Beleg (${strength}) festgehalten`;
      return {
        text: verb,
        detail: joinDetail(
          value,
          snippet,
          idea?.title,
          !snippet && iRef ? source : undefined,
        ),
        target: idea ? { to: "idea", num: idea.num } : undefined,
      };
    }
    case "assumption.add": {
      const idea = lookup.idea?.(row.ideaId);
      const iRef = idea ? `I-${idea.num}` : undefined;
      return {
        text: iRef
          ? `hat eine Annahme zu ${iRef} hinzugefügt`
          : "hat eine Annahme hinzugefügt",
        detail: joinDetail(excerpt(row.statement), idea?.title),
        target: idea ? { to: "idea", num: idea.num } : undefined,
      };
    }
    case "actor.provision":
      return { text: "ist dazugekommen" };
    case "actor.update":
      return {
        text: `hat das Profil von ${str(row.name) || str(row.handle)} geändert`,
      };
    case "agent.create":
      return { text: `hat den Agent ${str(row.handle)} angelegt` };
    case "token.create": {
      const owner = lookup.actor(row.actorId);
      return {
        text: `hat einen Token${owner ? ` für ${owner.kind === "agent" ? owner.handle : owner.name}` : ""} erstellt`,
      };
    }
    case "token.revoke":
      return { text: `hat den Token ${quote(row.name)} widerrufen` };
    // The address never reaches the history; the invited person's name does.
    case "invite.create":
    case "invite.resend":
    case "invite.withdraw": {
      const name = lookup.actor(row.actorId)?.name;
      const to = name ? `die Einladung an ${name}` : "eine Einladung";
      return {
        text:
          event.op === "invite.create"
            ? `hat ${name ?? "jemanden"} eingeladen`
            : event.op === "invite.resend"
              ? `hat ${to} erneut gesendet`
              : `hat ${to} zurückgezogen`,
      };
    }
    case "history.revert": {
      const original = event.revertsId
        ? lookup.event(event.revertsId)
        : undefined;
      if (!original) return { text: "hat eine Änderung rückgängig gemacht" };
      const inner = describe(original, lookup);
      return {
        text: "hat eine Änderung rückgängig gemacht",
        detail: inner.text.replace(/^hat /, ""),
        target: inner.target,
      };
    }
    default:
      return {
        text: `hat ${entityLabel[event.entity] ?? "etwas"} geändert`,
        detail: statusLabel[str(row.status) as keyof typeof statusLabel],
      };
  }
}

/** What a change looked like before and after, for expanding an entry. */
export type FieldChange = {
  before: string;
  after: string;
  /** A body: clamp both sides to a few lines. */
  long: boolean;
};

/** Fields of `task.update`, in the order `describe` names them. */
const updateFields = [
  "priority",
  "weight",
  "title",
  "body",
  "projectId",
  "dueOn",
] as const;

/**
 * The before/after of the one task field an event is about (title, body,
 * assignee, project, priority, weight, due date, blocker, status). Null for
 * creations and everything else.
 */
export function fieldChange(
  event: HistoryEvent,
  lookup: Pick<Lookup, "actor" | "project">,
): FieldChange | null {
  const before = event.before as Snapshot | null;
  const after = event.after as Snapshot | null;
  if (event.entity !== "task" || !before || !after) return null;
  const keys = changedKeys(before, after);
  const byOp: Record<string, string> = {
    "task.status": "status",
    "task.claim": "status",
    "task.approve": "status",
    "task.reject": "status",
    "task.restore": "status",
    sweep: "status",
    "task.assign": "assigneeId",
    "task.decline": "assigneeId",
    "task.block": "blocker",
    "task.unblock": "blocker",
    "todo.plan": "plannedOn",
  };
  const field =
    event.op === "task.update"
      ? updateFields.find((key) => keys.includes(key))
      : byOp[event.op];
  if (!field || !keys.includes(field)) return null;
  const show = (value: unknown): string => {
    switch (field) {
      case "status":
        return statusLabel[str(value) as keyof typeof statusLabel] ?? "–";
      case "priority":
        return priorityLabel[str(value) as keyof typeof priorityLabel] ?? "–";
      case "weight":
        return weightLabel[str(value) as keyof typeof weightLabel] ?? "–";
      case "assigneeId": {
        const actor = lookup.actor(value);
        return actor
          ? actor.kind === "agent"
            ? actor.handle
            : actor.name
          : "Niemand";
      }
      case "projectId":
        return lookup.project(value)?.name ?? "Kein Projekt";
      case "dueOn":
        return str(value)
          ? dateFormat.format(new Date(`${str(value)}T12:00:00`))
          : "Kein Datum";
      case "plannedOn":
        return str(value)
          ? dateFormat.format(new Date(`${str(value)}T12:00:00`))
          : "Kein Tag";
      case "body":
        return str(value).trim() || "Keine Beschreibung";
      case "blocker":
        return str(value) || "Kein Blocker";
      default:
        return str(value) || "–";
    }
  };
  return {
    before: show(before[field]),
    after: show(after[field]),
    long: field === "body",
  };
}

type KeyFacts = NonNullable<HistoryEvent["keys"]>;

const clock = new Intl.DateTimeFormat("de-DE", {
  hour: "2-digit",
  minute: "2-digit",
  timeZone: "Europe/Berlin",
});
const pgTime = (at: string) =>
  new Date(at.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00"));

function names(list: string[]) {
  if (list.length < 2) return list.join("") || "einen Schlüssel";
  return `${list.slice(0, -1).join(", ")} und ${list.at(-1)}`;
}

/**
 * Key events in words: "hat SPEECH_KEY für @funke bis 20:39 freigegeben".
 * Names come from the server's facts about the event, never values.
 */
function describeKey(
  event: HistoryEvent,
  facts: KeyFacts,
  lookup: Lookup,
): Description {
  // A person's own collection is stored as personal-<person id>; a project
  // may still be called personal-abteilung.
  const rest = facts.bundle?.startsWith("personal-")
    ? facts.bundle.slice("personal-".length)
    : null;
  const personal =
    rest &&
    (rest === lookup.me ||
      lookup.actor(rest) ||
      /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(rest))
      ? rest
      : null;
  // The server names keys with their collection (praxis/DATABASE_URL),
  // since two projects may each have a DATABASE_URL.
  const from = (collection: string) =>
    collection !== "personal"
      ? `„${collection}“`
      : !personal || personal === lookup.me
        ? "deinen eigenen Schlüsseln"
        : `den eigenen Schlüsseln von ${lookup.actor(personal)?.name ?? "jemandem"}`;
  const refs = (list: string[]) => {
    const groups = new Map<string, string[]>();
    for (const ref of list) {
      const at = ref.indexOf("/");
      const collection = at < 0 ? "" : ref.slice(0, at);
      groups.set(collection, [
        ...(groups.get(collection) ?? []),
        ref.slice(at + 1),
      ]);
    }
    if (!groups.size) return names([]);
    return [...groups]
      .map(([collection, keys]) =>
        collection ? `${names(keys)} aus ${from(collection)}` : names(keys),
      )
      .join(" und ");
  };
  const keys = refs(facts.names);
  const bundle = personal
    ? personal === lookup.me
      ? "deine eigenen Schlüssel"
      : `die eigenen Schlüssel von ${lookup.actor(personal)?.name ?? "jemandem"}`
    : facts.bundle
      ? `„${facts.bundle}“`
      : "eine Sammlung";
  const to = facts.to ? lookup.actor(facts.to) : undefined;
  const whom = to ? (to.kind === "agent" ? `@${to.handle}` : to.name) : "";
  const subject = (entry: string) => {
    if (entry === "role:member") return "allen Mitgliedern";
    if (entry === "role:owner") return "der Workspace-Leitung";
    if (entry.startsWith("group:")) return `der Gruppe ${entry.slice(6)}`;
    const person = lookup.actor(entry);
    return person ? person.name : "jemandem";
  };
  const after = event.after as Snapshot | null;
  const until = facts.until ? ` bis ${clock.format(pgTime(facts.until))}` : "";
  const language = lookup.language ?? "de";
  const machine = facts.machine ?? t(language, "keyExtensions.anyMachine");
  const agent = facts.handle ?? (to?.kind === "agent" ? to.handle : undefined);
  const target =
    agent && facts.machine !== undefined
      ? t(language, "keyExtensions.historyTarget", { agent, machine })
      : whom;
  if (facts.action === "extend" && facts.originId && facts.until && agent)
    return {
      text: t(language, "keyExtensions.historyExtended", {
        origin: facts.originId,
        agent,
        machine,
        until: formatClock(language, pgTime(facts.until)),
      }),
    };
  if (event.op === "request.answer" && facts.until && target)
    return {
      text: t(language, "keyExtensions.historyReleased", {
        names: keys,
        target,
        until: formatClock(language, pgTime(facts.until)),
      }),
    };
  if (facts.action === "attempt")
    return { text: "hat versucht, einen Schlüssel abzurufen" };
  switch (event.op) {
    case "key.create":
      return { text: `hat die Sammlung ${bundle} angelegt` };
    case "key.update":
      return { text: `hat die Sammlung ${bundle} geändert` };
    case "key.archive":
      return { text: `hat die Sammlung ${bundle} archiviert` };
    case "key.set":
      return {
        text:
          typeof after?.version === "number" && after.version > 1
            ? `hat einen neuen Wert für ${keys} gespeichert`
            : `hat ${keys} gespeichert`,
      };
    case "key.import":
      return { text: `hat ${keys} gespeichert` };
    case "key.restore":
      return { text: `hat einen früheren Wert von ${keys} zurückgeholt` };
    case "key.erase":
      return { text: `hat ${keys} gelöscht` };
    case "key.move":
      return { text: `hat ${keys} verschoben` };
    case "key.grant":
      return {
        text: `hat ${facts.granted.map(subject).join(", ") || "jemandem"} Zugriff auf ${bundle} gegeben`,
      };
    case "key.revoke":
      return {
        text: `hat ${facts.revoked.map(subject).join(", ") || "jemandem"} den Zugriff auf ${bundle} entzogen`,
      };
    case "key.rule":
      return { text: `hat eine Regel für ${bundle} gesetzt` };
    case "key.group":
      return { text: "hat eine Schlüssel-Gruppe geändert" };
    case "key.request":
      return { text: `hat ${keys}${target ? ` für ${target}` : ""} angefragt` };
    case "key.end":
      return {
        text: `hat die Freigabe von ${keys}${target ? ` für ${target}` : ""} beendet`,
      };
    case "key.reveal":
      return {
        text:
          facts.action === "copy"
            ? `hat ${keys} kopiert`
            : `hat ${keys} angezeigt`,
      };
    case "key.fetch":
      return { text: `hat ${keys} abgerufen` };
    case "key.rewrap":
      return { text: "hat die Schlüssel neu verschlüsselt" };
    case "key.ssh-register":
      return { text: "hat einen SSH-Schlüssel hinterlegt" };
    case "request.answer": {
      const answered = (event.after ?? {}) as Snapshot;
      const selections = Array.isArray(answered.selections)
        ? answered.selections
        : [];
      if (answered.verdict !== "yes" || !selections.length)
        return {
          text: `hat die Anfrage${whom ? ` von ${whom}` : ""} nach ${keys} abgelehnt`,
        };
      return {
        text: `hat ${refs(selections.map(String))}${whom ? ` für ${whom}` : ""}${until} freigegeben`,
      };
    }
    case "sweep":
      return {
        text: `Die Freigabe von ${keys}${whom ? ` für ${whom}` : ""} ist abgelaufen`,
      };
    default:
      return { text: `hat ${keys} geändert` };
  }
}
