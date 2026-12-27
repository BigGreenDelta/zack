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
 * notice, a time reminder, a settled wiki digest, a request that is answered,
 * withdrawn, returned, decided elsewhere or that the person can only
 * acknowledge. Keys follow the same rule: a key request is an approval
 * request, a blocker while it waits for this person and a record once
 * granted, declined, withdrawn or expired; a question past its deadline is a
 * record too (the agent went on with its fallback), still answerable; the note that a grant ended
 * (`key_ended`, what was fetched) is a record of its own, like
 * `agent_connected`. A meeting is one card whose proposals live on the
 * meeting entry: a blocker while any wait for this person, else a record.
 *
 * Pure and free of database imports, so the browser loads the same file.
 */

import { pageCardActions } from "./page-cards.ts";

export * from "./page-cards.ts";

export type InboxRole = "blocker" | "record";

/**
 * The `action` of a row that says a connection is gone and only its person
 * can bring it back: an agent's sign-in, or Google Meet (a `notice`).
 */
export const reconnectAction = "reconnect";
/** The `action` of the row that says what stands still since someone was switched off. */
export const reassignAction = "reassign";
/** An `agent_connected` row or a `notice` with one of these waits for its person. */
export const waitingActions = [
  "chore-access",
  reconnectAction,
  reassignAction,
  ...pageCardActions,
];

/**
 * The `action` of a meeting's row while nobody has read the meeting: the
 * model could not, and its owner has no agent that would. It names the one
 * thing that helps: trying again, or connecting an agent.
 */
export const unreadMeetingActions = ["retry", "connect-agent"] as const;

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
  /** What kind of comment it is: `blocker` while it is what stops the task now. */
  commentKind?: string | null;
  /** What stops the task now; null once somebody resolved it. */
  blocker?: string | null;
  experimentId?: string | null;
  ideaId?: string | null;
  idea?: number | null;
  ideaCommentId?: string | null;
  portfolioSuggestionId?: string | null;
  week?: string | null;
  memoryDigestId?: string | null;
  /** A meeting's card: whether Zack asks to read it, how many proposals wait. */
  meetingId?: string | null;
  meetingState?: string | null;
  meetingProposals?: number | null;
  /** The handle of whoever made the thing the row is about. */
  from?: string | null;
  sourceId?: string | null;
  createdAt?: string | null;
  /** Put away until then: a sleeping row is never bundled with an awake one. */
  snoozedUntil?: string | Date | null;
  /** A question on the task itself, and its answer once there is one. */
  options?: readonly string[] | null;
  answer?: string | null;
  /** Someone outside the maker's circle put the task on this list. */
  assignedByColleague?: boolean | null;
  /** Who made the task the row is about, and for which person that maker works. */
  creatorKind?: string | null;
  creatorOwnerId?: string | null;
  /** The person the assignee works for (an agent's owner). */
  assigneeOwnerId?: string | null;
  /** The maker's person asks to approve every task first (autonomy "approval"). */
  creatorOwnerApproves?: boolean | null;
  /** The maker was removed (agent.delete): no agent follows up on it. */
  creatorDisabled?: boolean | null;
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
  handoff: {
    recoveredRunId?: string | null;
    capability?: string | null;
    target?: string | null;
    ownerNotifiedAt?: string | null;
    form?: string | null;
  } | null;
  /** The lost run a recovery question is about. */
  recoveryRunId?: string | null;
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

/**
 * The fields a card key of more than one row is made of (`inboxCardKey`):
 * rows of one card share one of them. Every other key names the row itself.
 */
export const inboxCardFields = [
  "requestId",
  "meetingId",
  "portfolioSuggestionId",
  "memoryDigestId",
  "taskId",
  "commentId",
  "experimentId",
  "ideaId",
  "ideaCommentId",
] as const satisfies readonly (keyof InboxRowFacts)[];

/** The card a row belongs to. Rows with the same key are one card. */
export function inboxCardKey(row: InboxRowFacts) {
  if (row.reviewAreas) return `areas:${row.id}`;
  if (row.kind === "notice") return `notice:${row.id}`;
  if (row.kind === "memory_digest" && row.memoryDigestId)
    return `memory_digest:${row.memoryDigestId}`;
  if (row.kind === "agent_connected") return `agent_connected:${row.id}`;
  if (row.kind === "key_ended") return `key_ended:${row.id}`;
  if (row.kind === "doc_change") return `doc_change:${row.id}`;
  if (row.requestId) return `request:${row.requestId}`;
  // A meeting is one card however many proposals it carries.
  if (row.kind === "meeting" && row.meetingId)
    return `meeting:${row.meetingId}`;
  if (row.portfolioSuggestionId)
    return `portfolio:${row.portfolioSuggestionId}`;
  if (taskKinds.has(row.kind) && (row.task != null || row.idea != null)) {
    switch (row.kind) {
      case "suggestion":
      case "mention":
        return `${row.kind}:${row.commentId ?? row.ideaCommentId}`;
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

const minute = 60_000;

/**
 * A task an agent made for the person it works for (or another agent of that
 * person) goes onto their list without asking: the row says so, it does not
 * wait. Not for a task someone else made, one a colleague assigned, or one
 * handed back with a comment. The row does not tell whether the agent created
 * the task confirmed or assigned it later: both are the agent putting work on
 * its own person's list on their word (the circle rule, ops/records.ts).
 */
function ownAgentAssignment(row: InboxRowFacts, viewerId: string) {
  return (
    row.kind === "assigned" &&
    !row.commentId &&
    !row.assignedByColleague &&
    row.creatorKind === "agent" &&
    !!row.creatorOwnerId &&
    (row.creatorOwnerId === viewerId ||
      row.creatorOwnerId === row.assigneeOwnerId)
  );
}

/**
 * A person took a lost hand-over's run over themselves ("Take over
 * yourself" on its recovery card): they are its target and its reviewer, and
 * it was decided once. request.answer, the sweep, Slack, the role and the
 * web card read this one test (the desktop mirrors it in `taken_over`).
 */
export function takenOver(
  request: Pick<
    InboxRequestFacts,
    "targetId" | "reviewerId" | "decision" | "handoff"
  >,
) {
  return (
    !!request.targetId &&
    request.reviewerId === request.targetId &&
    request.decision === "once" &&
    !!request.handoff?.recoveredRunId
  );
}

/**
 * A draft one of this person's own agents made waits for nobody: the agent
 * files what it wants to suggest, the person looks when they like. It is one
 * bundled line under Notiert, never in the pile or a count, so thirty drafts
 * from a meeting never hide what an agent is blocked on. Unless the person
 * set their agents' autonomy to "approval": then every draft is the approval.
 * A removed agent's draft has nobody left to follow it up: the person decides.
 * And what an agent took from a conversation (`sourceId`) is what was said
 * there, a promise to a customer among it: the person decides, on one card
 * per conversation (`groupBursts`).
 */
function ownAgentDraft(row: InboxRowFacts, viewerId: string) {
  return (
    row.kind === "draft" &&
    !row.sourceId &&
    row.creatorKind === "agent" &&
    row.creatorOwnerId === viewerId &&
    !row.creatorOwnerApproves &&
    !row.creatorDisabled
  );
}

/**
 * Whether the deadline ended this request: the agent went on with its
 * fallback. A step only the person can do (`action`) has no other way on, so
 * its deadline ends nothing: it stays open until it is done, declined or
 * withdrawn. The server's state, the sweep and Slack read this one test;
 * `requestExpiredSql` (ops/request-access.ts) says the same in SQL.
 */
export function requestExpired(
  request: Pick<InboxRequestFacts, "action" | "fallbackAt" | "deadline">,
  now: Date,
) {
  return (
    !!request.fallbackAt ||
    (!request.action && Date.parse(request.deadline) <= +now)
  );
}

/**
 * What a request asks of this viewer: an answer the agent waits for (`now`),
 * one it went on without but still takes (`late`), or nothing (`no`). A card
 * that asks `now` is a blocker; a `late` one is a record with its answers.
 */
export function requestAsks(
  request: InboxRequestFacts | null | undefined,
  viewerId: string,
  now: Date,
): "now" | "late" | "no" {
  // Gone, withdrawn, stopped, closed or answered: nothing left to decide.
  if (
    !request ||
    request.question.withdrawal ||
    request.stoppedAt ||
    request.closedAt ||
    request.answeredAt
  )
    return "no";
  // A request asks only its recipient; the rest of its audience (the agent's
  // person, the sending owner of a hand-over) reads it and is asked nothing.
  if ((request.reviewerId ?? request.ownerId) !== viewerId) return "no";
  const expired = requestExpired(request, now);
  const tookOver = takenOver(request) && request.targetId === viewerId;
  // Too late for these: an approval, a takeover from before takeovers stayed
  // open, a credential (its card offers only the private field), a delivery
  // of a run the person took over, a recovery of a lost run, a live prompt.
  if (
    expired &&
    (request.approval ||
      request.action ||
      request.prompt ||
      tookOver ||
      request.handoff?.form === "credential" ||
      request.recoveryRunId)
  )
    return "no";
  if (request.approval || request.action) return "now";
  // A hand-over waits for the person who reviews it, until decided.
  if (request.handoff && request.targetId && !tookOver)
    return expired || request.decision ? "no" : "now";
  // An offline named agent or an unclaimed tag waits on agents until an
  // explicit escalation asks the owner.
  if (
    (request.handoff?.target || request.handoff?.capability) &&
    !request.targetId &&
    !request.handoff.ownerNotifiedAt
  )
    return "no";
  // A terminal-only harness prompt can only be acknowledged here.
  if (request.prompt && !request.prompt.interactive) return "no";
  return expired ? "late" : "now";
}

export function requestRole(
  request: InboxRequestFacts | null | undefined,
  viewerId: string,
  now: Date,
): InboxRole {
  return requestAsks(request, viewerId, now) === "now" ? "blocker" : "record";
}

/**
 * Whether a line of the daily wiki digest still asks for a click. "More",
 * already-dormant projects and hints (broken links, tasks that look alike, a
 * statement no source backs) need no answer, so they never make the digest
 * wait (web, desktop, push, Slack and prime count the same way).
 */
export function digestLineWaits(line: { kind: string; resolved?: boolean }) {
  return (
    !line.resolved &&
    line.kind !== "more" &&
    line.kind !== "task_duplicates" &&
    line.kind !== "fact_flag" &&
    line.kind !== "lint" &&
    line.kind !== "dormant_project"
  );
}

/** Nobody has read this meeting, and its owner has to do something about it. */
export function unreadMeeting(
  row: Pick<InboxRowFacts, "action" | "meetingState">,
) {
  return (
    row.meetingState === "agent" &&
    unreadMeetingActions.some((action) => action === row.action)
  );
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
  // An agent that lost its connection stands still until its person reconnects
  // it; so does the work of someone switched off until another takes it, and
  // no meeting arrives until someone reconnects Google.
  if (
    (row.kind === "agent_connected" || row.kind === "notice") &&
    row.action &&
    waitingActions.includes(row.action)
  )
    return "blocker";
  // A new or ended agent connection is told, not asked: it was approved
  // when the prompt was copied or the consent page was confirmed. So is a
  // key grant that ended: it lists what was fetched, nobody waits. So is an
  // agent's sourced wiki change: applied, with one step to take it back.
  if (
    row.reviewAreas ||
    row.kind === "notice" ||
    row.kind === "agent_connected" ||
    row.kind === "key_ended" ||
    row.kind === "doc_change"
  )
    return "record";
  // The daily wiki digest waits while a line still asks for a click (a
  // suggestion, a draft, a page to confirm, a project to wake); once all are
  // settled it is only a record of the day.
  if (row.kind === "memory_digest")
    return row.digestOpen ? "blocker" : "record";
  if (row.requestId) return requestRole(request, viewerId, now);
  // A meeting waits while Zack asks whether to read it, while nobody could
  // read it or while proposals are open for this person; a settled meeting
  // is a record.
  if (row.kind === "meeting")
    return row.meetingState === "asking" ||
      row.meetingProposals ||
      unreadMeeting(row)
      ? "blocker"
      : "record";
  if (row.portfolioSuggestionId) return "blocker";
  if (taskKinds.has(row.kind)) {
    if (row.task == null && row.idea == null) return "record";
    if (row.kind === "draft")
      return row.record || ownAgentDraft(row, viewerId) ? "record" : "blocker";
    return ownAgentAssignment(row, viewerId) ? "record" : "blocker";
  }
  if (row.kind === "time_submitted") return row.week ? "blocker" : "record";
  return "record";
}

/**
 * Drafts that one agent made for this person in one go are one card (a
 * "burst"): the rows of one source, whoever filed them, or one maker's stream
 * with no gap longer than `burstGapMinutes` and no longer than
 * `burstSpanHours` in all.
 * A source is one go by definition however long its drafts took; a stream
 * breaks into two cards when the agent pauses or keeps going for hours, so
 * unrelated work from different hours is never glued. A single draft stays an
 * ordinary card. Computed from what the rows carry (no stored batch), so
 * every counter that counts cards follows.
 */
export const burstGapMinutes = 20;
export const burstSpanHours = 2;

export const isBurstCard = (card: string) => card.startsWith("burst:");

/**
 * Tasks one sender put on this person's list are one card as well, however
 * long that took: they are open already and accepting only takes note of
 * them. Not a task handed back (it says why) and not one with a question.
 * Only for a reader that draws them (`inbox.list` `bundles`): an app from
 * before shows a key it does not know as its first task and clears them all.
 */
export const isAssignmentsCard = (card: string) => card.startsWith("assigned:");

/** The sender whose bundle this row joins, or null when it is its own card. */
function assignmentsKey(
  row: InboxRowFacts & { role: InboxRole },
  now: Date,
): string | null {
  if (
    row.kind !== "assigned" ||
    row.role !== "blocker" ||
    row.task == null ||
    !row.from ||
    row.commentId ||
    (row.options?.length && !row.answer)
  )
    return null;
  const until = row.snoozedUntil ? new Date(row.snoozedUntil) : null;
  return `assigned:${row.from}${until && until > now ? `:${until.toISOString()}` : ""}`;
}

/**
 * The rows with their `card` replaced for drafts that form a burst and for
 * assignments of one sender. Only rows that wait for the person
 * (`role: "blocker"`) take part; an agent's own notes stay what they are. The
 * key of a source's burst is fixed by the source; a stream's is anchored on
 * its earliest draft; that of assignments is their sender.
 */
export function groupBursts<
  T extends InboxRowFacts & { card: string; role: InboxRole },
>(rows: readonly T[], now = new Date(), assignments = true): T[] {
  const parties = new Map<string, T[]>();
  const senders = new Map<string, T[]>();
  // A task with another open row (an expiring one, a review) keeps its card.
  const shared = new Map<string, number>();
  for (const row of rows) shared.set(row.card, (shared.get(row.card) ?? 0) + 1);
  for (const row of rows) {
    const sender =
      assignments && shared.get(row.card) === 1 && assignmentsKey(row, now);
    if (sender) senders.set(sender, [...(senders.get(sender) ?? []), row]);
    if (
      row.kind !== "draft" ||
      row.role !== "blocker" ||
      row.task == null ||
      !row.from ||
      !row.createdAt
    )
      continue;
    const key = row.sourceId ? `source:${row.sourceId}` : `from:${row.from}`;
    parties.set(key, [...(parties.get(key) ?? []), row]);
  }
  const keys = new Map<string, string>();
  for (const [key, party] of senders)
    if (party.length > 1) for (const row of party) keys.set(row.id, key);
  for (const party of parties.values()) {
    const [first] = party;
    const from = first.from as string;
    if (first.sourceId) {
      if (party.length > 1)
        for (const row of party)
          keys.set(row.id, `burst:source:${first.sourceId}`);
      continue;
    }
    const sorted = [...party].sort(
      (a, b) =>
        Date.parse(a.createdAt as string) - Date.parse(b.createdAt as string) ||
        (a.id < b.id ? -1 : 1),
    );
    let run: T[] = [];
    const close = () => {
      if (run.length > 1)
        for (const row of run) keys.set(row.id, `burst:${from}:${run[0].id}`);
      run = [];
    };
    for (const row of sorted) {
      const at = Date.parse(row.createdAt as string);
      const last = run.at(-1);
      if (
        last &&
        (at - Date.parse(last.createdAt as string) > burstGapMinutes * minute ||
          at - Date.parse(run[0].createdAt as string) >
            burstSpanHours * 60 * minute)
      )
        close();
      run.push(row);
    }
    close();
  }
  return rows.map((row) =>
    keys.has(row.id) ? { ...row, card: keys.get(row.id) as string } : row,
  );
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

/** What the one order of the pile reads of a card (the apps' cards have it). */
export type CardOrder = {
  key: string;
  at: string;
  due?: string | null;
  /** Somebody is stopped on it until the person acts. */
  waiting?: unknown;
  from?: { kind?: string | null } | null;
  draft?: boolean;
  type?: string;
};

/**
 * The one order of the pile. First what somebody is stopped on until this
 * person acts (a key request, an approval, a takeover, a credential, a
 * question, a blocker that names them: a card with `waiting`; only a
 * terminal-only prompt is not), the earliest deadline first. Then what people want before what agents want,
 * and a draft (one or a bundle) after everything an agent is blocked on;
 * inside each, the earlier deadline first, then the older arrival. Never by
 * any other kind: a kind is something the stack does not know. The server
 * slices `inbox.list` by it, the web draws by it.
 */
export function compareCards(a: CardOrder, b: CardOrder) {
  const waits = (card: CardOrder) => (card.waiting ? 0 : 1);
  if (waits(a) !== waits(b)) return waits(a) - waits(b);
  const from = (card: CardOrder) => (card.from?.kind === "agent" ? 1 : 0);
  if (from(a) !== from(b)) return from(a) - from(b);
  const proposal = (card: CardOrder) =>
    card.draft || card.type === "burst" ? 1 : 0;
  if (proposal(a) !== proposal(b)) return proposal(a) - proposal(b);
  if ((a.due ?? null) !== (b.due ?? null)) {
    if (!a.due) return 1;
    if (!b.due) return -1;
    return a.due < b.due ? -1 : 1;
  }
  if (a.at !== b.at) return a.at < b.at ? -1 : 1;
  return a.key < b.key ? -1 : a.key > b.key ? 1 : 0;
}

/**
 * A blocker on this person's task, on one they gave, or that names them, and
 * it still stops the task: work stands still until they act.
 */
export function blockerNamesYou(row: InboxRowFacts) {
  return (
    row.kind === "mention" && row.commentKind === "blocker" && !!row.blocker
  );
}

/** When the first of a sender's bundled assignments is due. */
export function firstDue(rows: readonly { dueOn?: string | null }[]) {
  return rows
    .flatMap(({ dueOn }) => dueOn ?? [])
    .toSorted()
    .at(0);
}

/** A card of `inbox.list` rows as the apps draw it, for `compareCards`. */
export function cardOrder(card: {
  key: string;
  role: InboxRole;
  rows: readonly (InboxRowFacts & {
    fromKind?: string | null;
    dueOn?: string | null;
    expiresAt?: string | null;
    experimentDueOn?: string | null;
    revisitOn?: string | null;
    requestDeadline?: string | null;
  })[];
}): CardOrder {
  const [lead] = card.rows;
  return {
    key: card.key,
    at: card.rows.reduce(
      (first, row) =>
        row.createdAt && row.createdAt < first ? row.createdAt : first,
      lead.createdAt ?? "",
    ),
    due: lead.requestId
      ? lead.requestDeadline
      : lead.kind === "expiry"
        ? lead.expiresAt?.slice(0, 10)
        : isAssignmentsCard(card.key)
          ? firstDue(card.rows)
          : (lead.dueOn ?? lead.experimentDueOn ?? lead.revisitOn),
    waiting:
      card.role === "blocker" && (!!lead.requestId || blockerNamesYou(lead)),
    from: { kind: lead.requestId ? "agent" : lead.fromKind },
    draft: card.rows.every(
      (row) => row.kind === "draft" || row.kind === "idea_draft",
    ),
    type: card.key.startsWith("burst:") ? "burst" : undefined,
  };
}

/** The cards that wait for the person: the pile, and every count of it. */
type WaitingRow = {
  card: string;
  role: InboxRole;
  snoozedUntil?: string | null;
};
export function waitingCards<T extends WaitingRow>(
  rows: readonly T[],
  now = new Date(),
) {
  return inboxCards(
    rows.filter(
      (row) => !row.snoozedUntil || Date.parse(row.snoozedUntil) <= +now,
    ),
  ).filter((card) => card.role === "blocker");
}

/**
 * How many cards wait for the person: those in these rows, plus the waiting
 * cards `inbox.list` left out past its `limit` (`waitingLeft`, on every row).
 */
export function waitingCount<T extends WaitingRow & { waitingLeft?: number }>(
  rows: readonly T[],
  now = new Date(),
) {
  return (
    waitingCards(rows, now).length +
    rows.reduce((left, row) => Math.max(left, row.waitingLeft ?? 0), 0)
  );
}
