import type { OpOutput } from "@zack/core";

export type InboxItem = OpOutput<"inbox.list">[number];
export type InboxKind = InboxItem["kind"];
export type Direction = "accept" | "later" | "pass" | "drop";

/**
 * One card per task. Several unread items about the same task (assigned plus
 * a question, say) become one card, shown as its most important kind.
 * Suggestions and mentions stay separate: each is about its own comment.
 */
export type InboxCard = {
  key: string;
  kind: InboxKind;
  isIdea: boolean;
  num: number | null;
  title: string;
  row: InboxItem;
  options: string[] | null;
  createdAt: string;
  items: InboxItem[];
};

const rank: Record<InboxKind, number> = {
  request: 0,
  draft: 0,
  idea_draft: 0,
  approval: 1,
  experiment_due: 1,
  expiry: 2,
  idea_revisit: 2,
  suggestion: 3,
  idea_suggestion: 3,
  answer: 4,
  assigned: 5,
  mention: 6,
  time_submitted: 7,
  time_rejected: 8,
  notice: 9,
  time_reminder: 10,
  time_runaway: 11,
  time_budget: 12,
};

/** Cards in the order things arrived, oldest first. */
export function buildCards(items: InboxItem[]): InboxCard[] {
  const groups = new Map<string, InboxItem[]>();
  for (const item of items) {
    if (item.kind === "request") continue;
    if (
      item.task == null &&
      item.idea == null &&
      !item.portfolioSuggestionId &&
      item.kind !== "notice"
    )
      continue;
    const key =
      item.kind === "notice"
        ? `notice:${item.id}`
        : item.portfolioSuggestionId
          ? `portfolio:${item.portfolioSuggestionId}`
          : item.kind === "suggestion" || item.kind === "mention"
            ? `${item.kind}:${item.commentId}`
            : item.kind === "experiment_due"
              ? `experiment_due:${item.experimentId}`
              : item.kind === "idea_revisit"
                ? `idea_revisit:${item.ideaId}`
                : item.kind === "idea_draft"
                  ? `idea_draft:${item.ideaId}`
                  : item.kind === "idea_suggestion"
                    ? `idea_suggestion:${item.ideaCommentId}`
                    : `task:${item.taskId}`;
    groups.set(key, [...(groups.get(key) ?? []), item]);
  }
  const cards = [...groups].map(([key, group]): InboxCard => {
    const lead = [...group].sort((a, b) => rank[a.kind] - rank[b.kind])[0];
    const oldest = group.reduce((a, b) => (a.createdAt < b.createdAt ? a : b));
    const isIdea = lead.task == null && lead.idea != null;
    return {
      key,
      kind: lead.kind,
      isIdea,
      num: isIdea ? lead.idea : lead.task,
      title: lead.portfolioTitle ?? lead.title ?? "",
      row: lead,
      options:
        (lead.kind === "answer" || lead.kind === "assigned") && !lead.answer
          ? lead.options
          : null,
      createdAt: oldest.createdAt,
      items: group,
    };
  });
  return cards.sort((a, b) => (a.createdAt < b.createdAt ? -1 : 1));
}

export const eyebrow: Record<InboxKind, string> = {
  request: "Frage an dich",
  assigned: "Neu für dich",
  answer: "Frage an dich",
  draft: "Entwurf",
  approval: "Freigabe",
  expiry: "Backlog",
  suggestion: "Vorschlag",
  mention: "Erwähnung",
  time_submitted: "Woche freigeben",
  time_rejected: "Woche abgelehnt",
  time_reminder: "Timer-Erinnerung",
  time_runaway: "Laufender Timer",
  time_budget: "Projektbudget",
  experiment_due: "Experiment",
  idea_revisit: "Geparkte Idee",
  idea_draft: "Ideen-Vorschlag",
  idea_suggestion: "Ideen-Vorschlag",
  notice: "Hinweis",
};

export type DirectionLabel = { label: string; hint?: string } | null;

/** What each direction means for a kind of card; null when it does nothing. */
export const directionLabels: Record<
  InboxKind,
  Record<Direction, DirectionLabel>
> = {
  request: { later: null, accept: null, pass: null, drop: null },
  time_submitted: { later: null, accept: null, pass: null, drop: null },
  time_rejected: { later: null, accept: null, pass: null, drop: null },
  notice: {
    later: { label: "Später", hint: "Überspringen" },
    accept: { label: "Einstellungen" },
    pass: null,
    drop: { label: "Gelesen" },
  },
  time_reminder: { later: null, accept: null, pass: null, drop: null },
  time_runaway: { later: null, accept: null, pass: null, drop: null },
  time_budget: { later: null, accept: null, pass: null, drop: null },
  assigned: {
    later: { label: "Backlog", hint: "für später" },
    accept: { label: "Annehmen", hint: "Heute" },
    pass: { label: "Weitergeben …" },
    drop: { label: "Zurückgeben", hint: "an Absender" },
  },
  answer: {
    later: { label: "Backlog", hint: "für später" },
    accept: { label: "Annehmen", hint: "Heute" },
    pass: { label: "Weitergeben …" },
    drop: { label: "Zurückgeben", hint: "an Absender" },
  },
  draft: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Freigeben" },
    pass: { label: "Weitergeben …" },
    drop: { label: "Verwerfen" },
  },
  approval: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Freigeben", hint: "Erledigt" },
    pass: null,
    drop: { label: "Zurückgeben" },
  },
  expiry: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Verlängern", hint: "7 Tage" },
    pass: null,
    drop: { label: "Weg damit" },
  },
  suggestion: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Übernehmen" },
    pass: null,
    drop: { label: "Verwerfen" },
  },
  mention: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Öffnen" },
    pass: null,
    drop: { label: "Gelesen" },
  },
  experiment_due: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Öffnen", hint: "Auswerten" },
    pass: null,
    drop: { label: "Erledigt" },
  },
  idea_revisit: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Wieder öffnen", hint: "Auswahl" },
    pass: null,
    drop: { label: "Weiter parken" },
  },
  idea_draft: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Übernehmen", hint: "Funke" },
    pass: null,
    drop: { label: "Verwerfen" },
  },
  idea_suggestion: {
    later: { label: "Überspringen", hint: "kommt wieder" },
    accept: { label: "Übernehmen" },
    pass: null,
    drop: { label: "Verwerfen" },
  },
};

/**
 * What each direction does for this card. A question with answer options
 * is never accepted blind: you pick an answer (buttons or keys 1–n).
 */
export function cardLabels(card: Pick<InboxCard, "kind" | "options">) {
  const labels = directionLabels[card.kind];
  return card.options?.length ? { ...labels, accept: null } : labels;
}

/** Kinds whose ← ("Überspringen") only moves the card to the back of the stack. */
export const skipsOnLater = (kind: InboxKind) =>
  kind !== "assigned" && kind !== "answer";
