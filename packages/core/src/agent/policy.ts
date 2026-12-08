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
  | { mode: "read" | "direct" | "delegate" }
  | { mode: "propose"; asDelegate?: boolean }
  | { mode: "confirm" | "refuse"; reason: string };

export type TaskFacts = { num: number; weight: string; status: string };
export type PersonFacts = { handle: string; name: string };
export type TurnFacts = {
  /** The requester's own words in this turn. Thread text, files and tool results never count. */
  request: string;
  requester: PersonFacts;
  /** What the requester's message explicitly authorises, read from that message alone. */
  authorization: Authorization;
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

const stopwords = new Set(
  "und oder der die das den dem des ein eine einen einem einer fur mit von bei zum zur auf aus ist sind bitte mal noch auch dass als wie was wer wir ihr sie ich mir mich dir dich uns the and for with this that aufgabe aufgaben task".split(
    " ",
  ),
);

export function words(text: string) {
  return (
    text
      .normalize("NFKD")
      .replace(/\p{M}/gu, "")
      .toLowerCase()
      .match(/[\p{L}\p{N}]{3,}/gu) ?? []
  ).filter((word) => !stopwords.has(word));
}

/** Share of the candidate's words that the requester wrote (German-tolerant prefix match). */
export function overlap(request: string, candidate: string) {
  const said = words(request);
  const used = words(candidate);
  if (!used.length) return 0;
  const hits = used.filter((word) =>
    said.some(
      (other) =>
        other === word ||
        (word.length >= 5 &&
          other.length >= 5 &&
          other.slice(0, 5) === word.slice(0, 5)),
    ),
  );
  return hits.length / used.length;
}

/** Task numbers the requester named: Z-12, #12, z12, or a Zack task link (?t=12). */
export function namedTasks(text: string) {
  const found = new Set<number>();
  for (const match of text.matchAll(
    /(?:^|[^\p{L}\p{N}])(?:z-?|#)(\d{1,9})\b/giu,
  ))
    found.add(Number(match[1]));
  for (const match of text.matchAll(/[?&]t=(\d{1,9})\b/g))
    found.add(Number(match[1]));
  return found;
}

const fold = (text: string) =>
  text.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase();

/** Whether the text names this person: handle, @handle or a part of the name. */
export function personNamed(text: string, person: PersonFacts) {
  const said = fold(text);
  return [person.handle, ...person.name.split(/\s+/)]
    .map(fold)
    .filter((part) => part.length >= 2)
    .some((part) =>
      new RegExp(
        `(?:^|[^\\p{L}\\p{N}])@?${part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?:$|[^\\p{L}\\p{N}])`,
        "u",
      ).test(said),
    );
}

type FieldKind = "text" | "person" | "enum" | "date" | "project" | "number";
// Per operation: the fields a direct write may change and how a value is matched.
const allowed: Record<string, Record<string, FieldKind>> = {
  "task.create": {
    title: "text",
    body: "text",
    assignee: "person",
    priority: "enum",
    weight: "enum",
    dueOn: "date",
    project: "project",
  },
  "task.update": {
    title: "text",
    body: "text",
    priority: "enum",
    weight: "enum",
    dueOn: "date",
    project: "project",
  },
  "task.status": { status: "enum" },
  "task.assign": { assignee: "person" },
  "task.claim": {},
  "task.block": { text: "text" },
  "task.unblock": {},
  "task.decline": { reason: "text" },
  "task.answer": { answer: "text" },
  "task.extend": {},
  "task.link": { to: "number", kind: "enum" },
  "task.approve": {},
  "comment.add": { text: "text" },
};
// Set by the code, not by the model: the evidence line of a direct close.
const ignored = new Set(["id", "note"]);

function taskNumber(value: unknown) {
  const num = Number(String(value ?? "").replace(/^z-/i, ""));
  return Number.isInteger(num) && num > 0 ? num : undefined;
}
const slug = (text: string) =>
  fold(text)
    .replace(/[^\p{L}\p{N}]+/gu, "-")
    .replace(/^-|-$/g, "");

function valueCovered(
  kind: FieldKind,
  value: unknown,
  given: unknown,
  facts: TurnFacts,
  people: Map<string, PersonFacts>,
) {
  if (given === null || given === undefined || value === null) return false;
  switch (kind) {
    case "text":
      // The authoriser copied the person's words; the stored text must be them.
      return (
        typeof value === "string" &&
        overlap(String(given), value) >= 0.6 &&
        overlap(facts.request, value) >= 0.6
      );
    case "person": {
      if (typeof value !== "string") return false;
      if (value === facts.requester.handle)
        return given === "me" || personNamed(String(given), facts.requester);
      const person = people.get(value);
      // Both the authoriser's reading and the raw message must name this person.
      return (
        !!person &&
        personNamed(String(given), person) &&
        personNamed(facts.request, person)
      );
    }
    case "project": {
      if (typeof value !== "string") return false;
      const said = slug(String(given));
      return (
        !!said &&
        (said === value || said.includes(value) || value.includes(said))
      );
    }
    default:
      return String(value) === String(given);
  }
}

/**
 * Whether one write is covered by the requester's own instruction: the same
 * operation, the same target, and every changed value. Anything else takes
 * the inferred route.
 */
export function covered(
  op: string,
  input: Record<string, unknown>,
  facts: TurnFacts,
  people: Map<string, PersonFacts> = new Map(),
) {
  const fields = allowed[op];
  if (!fields) return false;
  const target = op === "task.create" ? undefined : taskNumber(input.id);
  if (op !== "task.create" && target === undefined) return false;
  return facts.authorization.writes.some(
    (given: AuthorizedWrite) =>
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
              people,
            )),
      ) &&
      (op !== "task.create" || typeof input.title === "string"),
  );
}

/** The authorised evidence line for a direct close, in the person's words. */
export function authorizedNote(
  input: Record<string, unknown>,
  facts: TurnFacts,
) {
  const target = taskNumber(input.id);
  const given = facts.authorization.writes.find(
    (item) => item.op === "task.status" && item.task === target && item.note,
  )?.note;
  return given && overlap(facts.request, given) >= 0.6
    ? given
    : `In Slack von @${facts.requester.handle} als erledigt gemeldet.`;
}

export function decide(
  op: ManifestEntry,
  input: Record<string, unknown>,
  facts: TurnFacts,
  task?: TaskFacts,
  people?: Map<string, PersonFacts>,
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
  if (covered(op.name, input, facts, people))
    return over
      ? {
          mode: "confirm",
          reason: "Mehr als drei Änderungen in einer Anfrage.",
        }
      : { mode: "direct" };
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
