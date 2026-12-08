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
  num: number;
  title: string;
  row: InboxItem;
  options: string[] | null;
  createdAt: string;
  items: InboxItem[];
};

const rank: Record<InboxKind, number> = {
  draft: 0,
  approval: 1,
  expiry: 2,
  suggestion: 3,
  answer: 4,
  assigned: 5,
  mention: 6,
  time_submitted: 7,
  time_rejected: 8,
};

/** Cards in the order things arrived, oldest first. */
export function buildCards(items: InboxItem[]): InboxCard[] {
  const groups = new Map<string, InboxItem[]>();
  for (const item of items) {
    if (item.task == null) continue;
    const key =
      item.kind === "suggestion" || item.kind === "mention"
        ? `${item.kind}:${item.commentId}`
        : `task:${item.taskId}`;
    groups.set(key, [...(groups.get(key) ?? []), item]);
  }
  const cards = [...groups].map(([key, group]): InboxCard => {
    const lead = [...group].sort((a, b) => rank[a.kind] - rank[b.kind])[0];
    const oldest = group.reduce((a, b) => (a.createdAt < b.createdAt ? a : b));
    return {
      key,
      kind: lead.kind,
      num: lead.task as number,
      title: lead.title ?? "",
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
  assigned: "Neu für dich",
  answer: "Frage an dich",
  draft: "Entwurf",
  approval: "Freigabe",
  expiry: "Backlog",
  suggestion: "Vorschlag",
  mention: "Erwähnung",
  time_submitted: "Woche freigeben",
  time_rejected: "Woche abgelehnt",
};

export type DirectionLabel = { label: string; hint?: string } | null;

/** What each direction means for a kind of card; null when it does nothing. */
export const directionLabels: Record<
  InboxKind,
  Record<Direction, DirectionLabel>
> = {
  time_submitted: { later: null, accept: null, pass: null, drop: null },
  time_rejected: { later: null, accept: null, pass: null, drop: null },
  assigned: {
    later: { label: "Später", hint: "Backlog" },
    accept: { label: "Annehmen", hint: "Heute" },
    pass: { label: "Weitergeben …" },
    drop: { label: "Zurückgeben", hint: "an Absender" },
  },
  answer: {
    later: { label: "Später", hint: "Backlog" },
    accept: { label: "Annehmen", hint: "Heute" },
    pass: { label: "Weitergeben …" },
    drop: { label: "Zurückgeben", hint: "an Absender" },
  },
  draft: {
    later: { label: "Später", hint: "Überspringen" },
    accept: { label: "Freigeben" },
    pass: { label: "Weitergeben …" },
    drop: { label: "Verwerfen" },
  },
  approval: {
    later: { label: "Später", hint: "Überspringen" },
    accept: { label: "Freigeben", hint: "Erledigt" },
    pass: null,
    drop: { label: "Zurückgeben" },
  },
  expiry: {
    later: { label: "Später", hint: "Überspringen" },
    accept: { label: "Verlängern", hint: "7 Tage" },
    pass: null,
    drop: { label: "Weg damit" },
  },
  suggestion: {
    later: { label: "Später", hint: "Überspringen" },
    accept: { label: "Übernehmen" },
    pass: null,
    drop: { label: "Verwerfen" },
  },
  mention: {
    later: { label: "Später", hint: "Überspringen" },
    accept: { label: "Öffnen" },
    pass: null,
    drop: { label: "Gelesen" },
  },
};

/** Kinds whose "Später" only moves the card to the back of the stack. */
export const skipsOnLater = (kind: InboxKind) =>
  kind !== "assigned" && kind !== "answer";
