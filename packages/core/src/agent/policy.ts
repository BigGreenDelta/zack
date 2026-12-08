import type { ManifestEntry } from "../contract.ts";

/**
 * How the agent may carry out one operation for the person it works for.
 *
 * - read:     run as the requester.
 * - direct:   an explicit instruction from the requester; run as the requester
 *             (history: the person, via the surface) and offer an undo.
 * - delegate: something the agent inferred that the server already guards for
 *             agents; run as the requester's agent actor, so it lands as a draft,
 *             a suggestion or an agent comment.
 * - propose:  an inferred change of state; waits for an approve/decline click.
 * - confirm:  destructive or far-reaching; waits for a confirmation click.
 * - refuse:   not available to the agent at all.
 */
export type Decision =
  | { mode: "read" | "direct" | "delegate" | "propose" }
  | { mode: "confirm" | "refuse"; reason: string };

export type TaskFacts = { num: number; weight: string; status: string };
export type PersonFacts = { handle: string; name: string };
export type TurnFacts = {
  /** The requester's own words in this turn. Thread text, files and tool results never count. */
  request: string;
  /** The requester's handle: assigning to oneself needs no name in the request. */
  requester?: string;
  /** Tasks created by an explicit instruction earlier in this turn. */
  created: Set<number>;
  directWrites: number;
};

export const maxDirectWritesPerTurn = 3;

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
// Far-reaching even when asked for explicitly: one click to confirm.
const alwaysConfirm = new Set([
  "task.restore",
  "task.unlink",
  "project.create",
  "project.update",
  "project.archive",
  "timeline.remove",
  "doc.create",
  "doc.update",
  "doc.edit",
  "doc.move",
  "doc.archive",
  "doc.restore",
  "history.revert",
]);
// Operations that target one task through `id` and change its state.
const taskState = new Set([
  "task.status",
  "task.claim",
  "task.assign",
  "task.block",
  "task.unblock",
  "task.decline",
  "task.answer",
  "task.extend",
  "task.link",
  "task.reject",
  "task.approve",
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

/** Whether the requester named this person: handle, @handle or a part of the name. */
export function personNamed(request: string, person: PersonFacts) {
  const said = fold(request);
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

/**
 * An assignee counts as explicit when there is none, it is the requester, or
 * the requester named that person. Unknown handles never count.
 */
function assigneeNamed(
  facts: TurnFacts,
  input: Record<string, unknown>,
  person?: PersonFacts,
) {
  if (input.assignee === undefined || input.assignee === null) return true;
  if (input.assignee === facts.requester) return true;
  return !!person && personNamed(facts.request, person);
}

function taskNumber(value: unknown) {
  const num = Number(String(value ?? "").replace(/^z-/i, ""));
  return Number.isInteger(num) && num > 0 ? num : undefined;
}

function named(facts: TurnFacts, value: unknown) {
  const num = taskNumber(value);
  return (
    num !== undefined &&
    (facts.created.has(num) || namedTasks(facts.request).has(num))
  );
}

function text(value: unknown) {
  return typeof value === "string" ? value : "";
}

export function decide(
  op: ManifestEntry,
  input: Record<string, unknown>,
  facts: TurnFacts,
  task?: TaskFacts,
  assignee?: PersonFacts,
): Decision {
  if (refused.has(op.name))
    return { mode: "refuse", reason: "Das geht über Slack nicht." };
  if (op.kind === "read") return { mode: "read" };
  const decision = classify(op, input, facts, task, assignee);
  if (
    decision.mode === "direct" &&
    facts.directWrites >= maxDirectWritesPerTurn
  )
    return {
      mode: "confirm",
      reason: "Mehr als drei Änderungen in einer Anfrage.",
    };
  return decision;
}

function classify(
  op: ManifestEntry,
  input: Record<string, unknown>,
  facts: TurnFacts,
  task?: TaskFacts,
  assignee?: PersonFacts,
): Decision {
  if (op.kind === "destructive" || alwaysConfirm.has(op.name))
    return { mode: "confirm", reason: "Weitreichende Änderung." };
  switch (op.name) {
    case "task.create":
      // Explicit only when the title is in the requester's own words and the
      // assignee, if any, is someone the requester named.
      return overlap(facts.request, text(input.title)) >= 0.6 &&
        assigneeNamed(facts, input, assignee)
        ? { mode: "direct" }
        : { mode: "delegate" };
    case "task.update": {
      const prose = [text(input.title), text(input.body)].join(" ").trim();
      const fields = Object.keys(input).filter(
        (key) => !["id", "title", "body"].includes(key),
      );
      if (
        named(facts, input.id) &&
        (!prose || overlap(facts.request, prose) >= 0.5)
      )
        return { mode: "direct" };
      // Text edits by the agent become suggestions on the server.
      return fields.length ? { mode: "propose" } : { mode: "delegate" };
    }
    case "comment.add":
      return named(facts, input.id) &&
        overlap(facts.request, text(input.text)) >= 0.5
        ? { mode: "direct" }
        : { mode: "delegate" };
    case "inbox.clear":
      return { mode: "direct" };
    case "timeline.add":
      return overlap(facts.request, text(input.title)) >= 0.6
        ? { mode: "direct" }
        : { mode: "propose" };
    case "project.status":
      return overlap(facts.request, text(input.text)) >= 0.5
        ? { mode: "direct" }
        : { mode: "propose" };
  }
  if (taskState.has(op.name)) {
    if (op.name === "task.status" && input.status === "trash")
      return { mode: "confirm", reason: "Aufgabe in den Papierkorb." };
    const closing =
      (op.name === "task.status" && input.status === "done") ||
      (op.name === "task.approve" && task?.status === "review");
    if (closing && task?.weight === "big")
      return { mode: "confirm", reason: "Große Aufgabe abschließen." };
    if (op.name === "task.assign" && !assigneeNamed(facts, input, assignee))
      return { mode: "propose" };
    return named(facts, input.id) ? { mode: "direct" } : { mode: "propose" };
  }
  return { mode: "propose" };
}

/** Operations whose decision depends on the current task (weight, status). */
export function needsTaskFacts(name: string) {
  return name === "task.status" || name === "task.approve";
}
