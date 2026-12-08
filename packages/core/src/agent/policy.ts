import type { ManifestEntry } from "../contract.ts";
import type { Authorization, AuthorizedWrite } from "./authorize.ts";

/**
 * How the agent may carry out one operation for the person it works for.
 *
 * - read:     run as the requester.
 * - direct:   covered by the requester's own instruction of this turn; run as
 *             the requester (history: the person, via the surface), with undo.
 * - delegate: inferred; run as the requester's agent actor, so the server's
 *             agent guards apply (drafts, suggestions, agent comments).
 * - propose:  inferred change of state; waits for an approve/decline click.
 *             `asDelegate`: the click runs it as the agent actor, not the human.
 * - confirm:  destructive or far-reaching; waits for a confirmation click.
 * - refuse:   not available to the agent at all.
 */
export type Decision =
  | { mode: "read" | "delegate" }
  /** entry: the authorisation entry this write uses up. */
  | { mode: "direct"; entry: number }
  | { mode: "propose"; asDelegate?: boolean }
  | { mode: "confirm"; reason: string; entry?: number }
  | { mode: "refuse"; reason: string };

export type TaskFacts = { num: number; weight: string; status: string };
export type PersonFacts = { handle: string; name: string };
export type TurnFacts = {
  /** The requester's own words in this turn. Thread text, files and tool results never count. */
  request: string;
  requester: PersonFacts;
  /** What the requester's message explicitly authorises, read from that message alone. */
  authorization: Authorization;
  /** Authorisation entries already used by a write of this turn. */
  used: number[];
  /** Writes carried out in this turn, direct and delegated. */
  writes: number;
};

export const maxWritesPerTurn = 3;

// Operations the agent never gets: identity, tokens, maintenance, raw ingest.
const refused = new Set([
  "actor.update",
  "agent.create",
  "token.create",
  "token.list",
  "token.revoke",
  "sweep",
  "source.ingest",
  "source.retry",
]);
// Far-reaching even when asked for explicitly: one click to confirm. Operations
// the registry marks destructive are confirmed anyway.
const alwaysConfirm = new Set([
  "task.restore",
  "task.reject",
  "project.create",
  "project.update",
  "project.status",
  "doc.create",
  "doc.update",
  "doc.edit",
  "doc.move",
  "doc.restore",
]);

export function agentMayUse(op: ManifestEntry) {
  return !refused.has(op.name);
}

const fold = (text: string) =>
  text.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase();
/** Case, accents and whitespace normalised; nothing else. */
const norm = (text: string) => fold(text).replace(/\s+/g, " ").trim();
/** Whether the value is written, literally, in the requester's message. */
const literal = (request: string, value: string) => {
  const said = norm(value);
  return !!said && norm(request).includes(said);
};

/** Canonical names a value can resolve to, loaded by the caller. */
export type Refs = {
  people: PersonFacts[];
  projects: { slug: string; name: string }[];
};
export const noRefs: Refs = { people: [], projects: [] };

/** A person's canonical handle: "me", an exact handle, or one exact name. */
export function resolvePerson(given: string, facts: TurnFacts, refs: Refs) {
  if (norm(given) === "me") return facts.requester.handle;
  const said = norm(given).replace(/^@/, "");
  const handles = refs.people.filter((person) => norm(person.handle) === said);
  if (handles.length === 1) return handles[0].handle;
  const names = refs.people.filter(
    (person) =>
      norm(person.name) === said || norm(person.name.split(/\s+/)[0]) === said,
  );
  return names.length === 1 ? names[0].handle : undefined;
}
/** A project's canonical slug: an exact slug or an exact name. */
export function resolveProject(given: string, refs: Refs) {
  const said = norm(given);
  const found = refs.projects.filter(
    (project) => norm(project.slug) === said || norm(project.name) === said,
  );
  return found.length === 1 ? found[0].slug : undefined;
}

type FieldKind = "text" | "person" | "project" | "exact";
// Per operation: the fields a direct write may change and how a value is matched.
const allowed: Record<string, Record<string, FieldKind>> = {
  "task.create": {
    title: "text",
    body: "text",
    assignee: "person",
    status: "exact",
    priority: "exact",
    weight: "exact",
    dueOn: "exact",
    project: "project",
  },
  "task.update": {
    title: "text",
    body: "text",
    priority: "exact",
    weight: "exact",
    dueOn: "exact",
    project: "project",
  },
  "task.status": { status: "exact" },
  "task.assign": { assignee: "person" },
  "task.claim": {},
  "task.block": { text: "text" },
  "task.unblock": {},
  "task.decline": { reason: "text" },
  "task.answer": { answer: "text" },
  "task.extend": {},
  "task.link": { to: "exact", kind: "exact" },
  "task.approve": {},
  "comment.add": { text: "text" },
};
// Set by the code, not by the model: the evidence line of a direct close.
const ignored = new Set(["id", "note"]);

function taskNumber(value: unknown) {
  const num = Number(String(value ?? "").replace(/^z-/i, ""));
  return Number.isInteger(num) && num > 0 ? num : undefined;
}

function valueCovered(
  kind: FieldKind,
  value: unknown,
  given: unknown,
  facts: TurnFacts,
  refs: Refs,
) {
  if (given === null || given === undefined || value === null) return false;
  switch (kind) {
    case "text":
      // Dictated words: written literally in the message, and exactly what is stored.
      return (
        typeof value === "string" &&
        typeof given === "string" &&
        norm(given) === norm(value) &&
        literal(facts.request, value)
      );
    case "person": {
      if (typeof value !== "string" || typeof given !== "string") return false;
      if (norm(given) !== "me" && !literal(facts.request, given)) return false;
      const handle = resolvePerson(given, facts, refs);
      return !!handle && handle === resolvePerson(value, facts, refs);
    }
    case "project": {
      if (typeof value !== "string" || typeof given !== "string") return false;
      if (!literal(facts.request, given)) return false;
      const slug = resolveProject(given, refs);
      return !!slug && slug === resolveProject(value, refs);
    }
    default:
      return String(value) === String(given);
  }
}

/**
 * The authorisation entry that covers this write: same operation, same target,
 * every changed value, and not yet used by another write of this turn.
 * -1: not covered; the write takes the inferred route.
 */
export function coverage(
  op: string,
  input: Record<string, unknown>,
  facts: TurnFacts,
  refs: Refs = noRefs,
) {
  const fields = allowed[op];
  if (!fields) return -1;
  if (op === "task.create" && typeof input.title !== "string") return -1;
  const target = op === "task.create" ? undefined : taskNumber(input.id);
  if (op !== "task.create" && target === undefined) return -1;
  return facts.authorization.writes.findIndex(
    (given: AuthorizedWrite, index: number) =>
      !facts.used.includes(index) &&
      given.op === op &&
      (op === "task.create" || given.task === target) &&
      Object.entries(input).every(
        ([key, value]) =>
          ignored.has(key) ||
          value === undefined ||
          (key in fields &&
            valueCovered(
              fields[key],
              value,
              given[key as keyof AuthorizedWrite],
              facts,
              refs,
            )),
      ),
  );
}

/** The evidence line for a direct close: the person's own words, or a plain record. */
export function authorizedNote(entry: AuthorizedWrite, facts: TurnFacts) {
  return entry.note && literal(facts.request, entry.note)
    ? entry.note.replace(/\s+/g, " ").trim()
    : `In Slack von @${facts.requester.handle} als erledigt gemeldet.`;
}

export function decide(
  op: ManifestEntry,
  input: Record<string, unknown>,
  facts: TurnFacts,
  task?: TaskFacts,
  refs: Refs = noRefs,
): Decision {
  if (refused.has(op.name))
    return { mode: "refuse", reason: "Das geht über Slack nicht." };
  if (op.kind === "read") return { mode: "read" };
  if (op.kind === "destructive" || alwaysConfirm.has(op.name))
    return { mode: "confirm", reason: "Weitreichende Änderung." };
  if (op.name === "task.status" && input.status === "trash")
    return { mode: "confirm", reason: "Aufgabe in den Papierkorb." };
  const closing =
    (op.name === "task.status" && input.status === "done") ||
    (op.name === "task.approve" && task?.status === "review");
  if (closing && task?.weight === "big")
    return { mode: "confirm", reason: "Große Aufgabe abschließen." };
  const over = facts.writes >= maxWritesPerTurn;
  const entry = coverage(op.name, input, facts, refs);
  if (entry >= 0)
    return over
      ? {
          mode: "confirm",
          reason: "Mehr als drei Änderungen in einer Anfrage.",
          entry,
        }
      : { mode: "direct", entry };
  // Inferred: the server's agent guards make these drafts, suggestions or agent comments.
  const prose = Object.keys(input).every((key) =>
    ["id", "title", "body"].includes(key),
  );
  const delegated =
    op.name === "task.create" ||
    op.name === "comment.add" ||
    (op.name === "task.update" && prose);
  if (delegated)
    return over ? { mode: "propose", asDelegate: true } : { mode: "delegate" };
  return { mode: "propose" };
}

/** Operations whose decision depends on the current task (weight, status). */
export function needsTaskFacts(name: string) {
  return name === "task.status" || name === "task.approve";
}
