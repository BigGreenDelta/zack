/**
 * Which Inbox rows are one card, and whether that card waits for its person.
 *
 * The one place that answers both questions. The server stamps every
 * `inbox.list` row with its `card` and `role`; the web pile, its header, the
 * rail and the app badge, the push badge, and Slack's digest all count with
 * `waitingCards`, so every number a person sees equals the cards in their
 * pile.
 *
 * A blocker waits for this person: a decision, an answer, an approval, work
 * handed to them. A record ("Notiert") blocks nobody and can only be taken
 * note of: an agent's note on its own work (records.ts), an informational
 * notice, a time reminder, a settled wiki digest, a request that is answered, withdrawn, returned,
 * decided elsewhere or that the person can only acknowledge.
 *
 * Pure and free of database imports, so the browser loads the same file.
 */

export type InboxRole = "blocker" | "record";

/** What a row says about itself; `inbox.list` rows carry all of it. */
export type InboxRowFacts = {
  id: string;
  kind: string;
  action?: string | null;
  reviewAreas?: boolean | null;
  taskId?: string | null;
  task?: number | null;
  requestId?: string | null;
  commentId?: string | null;
  experimentId?: string | null;
  ideaId?: string | null;
  idea?: number | null;
  ideaCommentId?: string | null;
  portfolioSuggestionId?: string | null;
  week?: string | null;
  memoryDigestId?: string | null;
};

/** The fields of a request the role depends on (a request row has them). */
export type InboxRequestFacts = {
  question: { multiple?: boolean | null; withdrawal?: unknown };
  answeredAt: string | null;
  fallbackAt: string | null;
  stoppedAt: string | null;
  closedAt: string | null;
  deadline: string;
  targetId: string | null;
  ownerId: string;
  reviewerId: string | null;
  decision: string | null;
  approval: unknown;
  action: unknown;
  clarify: unknown;
  prompt: { interactive?: boolean | null } | null;
  handoff: { recoveredRunId?: string | null } | null;
};

/** Rows about a task (or an idea) that the task card draws. */
const taskKinds = new Set([
  "assigned",
  "answer",
  "draft",
  "approval",
  "expiry",
  "suggestion",
  "mention",
  "experiment_due",
  "idea_revisit",
  "idea_draft",
  "idea_suggestion",
]);

/** Time rows to read, not to decide: a returned week, reminders, budgets. */
const timeNotices = new Set([
  "time_rejected",
  "time_runaway",
  "time_budget",
  "time_reminder",
]);

/** The card a row belongs to. Rows with the same key are one card. */
export function inboxCardKey(row: InboxRowFacts) {
  if (row.reviewAreas) return `areas:${row.id}`;
  if (row.kind === "notice") return `notice:${row.id}`;
  if (row.kind === "memory_digest" && row.memoryDigestId)
    return `memory_digest:${row.memoryDigestId}`;
  if (row.kind === "agent_connected") return `agent_connected:${row.id}`;
  if (row.requestId) return `request:${row.requestId}`;
  if (row.portfolioSuggestionId)
    return `portfolio:${row.portfolioSuggestionId}`;
  if (taskKinds.has(row.kind) && (row.task != null || row.idea != null)) {
    switch (row.kind) {
      case "suggestion":
      case "mention":
        return `${row.kind}:${row.commentId}`;
      case "experiment_due":
        return `experiment_due:${row.experimentId}`;
      case "idea_revisit":
      case "idea_draft":
        return `${row.kind}:${row.ideaId}`;
      case "idea_suggestion":
        return `idea_suggestion:${row.ideaCommentId}`;
      default:
        return `task:${row.taskId}`;
    }
  }
  if ((row.kind === "time_submitted" && row.week) || timeNotices.has(row.kind))
    return `time:${row.id}`;
  return `item:${row.id}`;
}

function requestRole(
  request: InboxRequestFacts | null | undefined,
  viewerId: string,
  now: Date,
): InboxRole {
  // Gone, withdrawn, stopped, closed or answered: nothing left to decide.
  if (
    !request ||
    request.question.withdrawal ||
    request.stoppedAt ||
    request.closedAt ||
    request.answeredAt
  )
    return "record";
  const expired = !!request.fallbackAt || Date.parse(request.deadline) <= +now;
  const tookOver =
    !!request.handoff?.recoveredRunId && request.targetId === viewerId;
  if (request.approval) return expired ? "record" : "blocker";
  if (request.action || request.clarify) return "blocker";
  if (request.handoff && request.targetId && !tookOver)
    // A hand-over waits only for the person who reviews it, until decided.
    return expired ||
      request.decision ||
      (request.reviewerId ?? request.ownerId) !== viewerId
      ? "record"
      : "blocker";
  if (tookOver && expired) return "record";
  if (request.question.multiple) return "blocker";
  // A terminal-only harness prompt can only be acknowledged here.
  if (request.prompt && (!request.prompt.interactive || expired))
    return "record";
  return "blocker";
}

/**
 * The role of one row for the person it belongs to. `record` is records.ts'
 * answer for a draft (an agent's own note); `request` the row's request.
 */
export function inboxRowRole(
  row: InboxRowFacts & { record?: boolean; digestOpen?: boolean | null },
  request: InboxRequestFacts | null | undefined,
  viewerId: string,
  now: Date,
): InboxRole {
  if (row.action === "withdrawn") return "record";
  // A new or ended agent connection is told, not asked: it was approved
  // when the prompt was copied or the consent page was confirmed.
  if (
    row.reviewAreas ||
    row.kind === "notice" ||
    row.kind === "agent_connected"
  )
    return "record";
  // The daily wiki digest waits while a line still asks for a click (a
  // suggestion, a draft, a page to confirm, a project to wake); once all are
  // settled it is only a record of the day.
  if (row.kind === "memory_digest")
    return row.digestOpen ? "blocker" : "record";
  if (row.requestId) return requestRole(request, viewerId, now);
  if (row.portfolioSuggestionId) return "blocker";
  if (taskKinds.has(row.kind)) {
    if (row.task == null && row.idea == null) return "record";
    return row.kind === "draft" && row.record ? "record" : "blocker";
  }
  if (row.kind === "time_submitted") return row.week ? "blocker" : "record";
  return "record";
}

/**
 * One card per key, a blocker when any of its rows waits for the person, in
 * the order the rows came. `rows` carry `card` and their own `role`.
 */
export function inboxCards<T extends { card: string; role: InboxRole }>(
  rows: readonly T[],
) {
  const cards = new Map<string, { key: string; role: InboxRole; rows: T[] }>();
  for (const row of rows) {
    const card = cards.get(row.card);
    if (card) {
      card.rows.push(row);
      if (row.role === "blocker") card.role = "blocker";
    } else cards.set(row.card, { key: row.card, role: row.role, rows: [row] });
  }
  return [...cards.values()];
}

/** The cards that wait for the person: the pile, and every count of it. */
export function waitingCards<T extends { card: string; role: InboxRole }>(
  rows: readonly T[],
) {
  return inboxCards(rows).filter((card) => card.role === "blocker");
}
