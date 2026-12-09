import { useQueries } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { fieldLimits } from "@zack/core/text-limits";
import { opQuery } from "../../lib/api";
import { useTaskActions } from "../../tasks/actions";
import { useTimeSettings } from "../../time/actions";
import {
  clockTime,
  decimal,
  duration,
  money,
  weekNumber,
} from "../../time/model";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * How time reaches the Inbox. Only a submitted week waiting for the owner's
 * approval is a blocker: a card in the pile (→ approve, or reject with a
 * reason). A returned week, a timer that ran too long, a start reminder and a
 * budget warning are records: Notiert rows that are never counted. All German
 * text of these cards is in this file.
 */

const text = {
  submitted: {
    eyebrow: "Woche freigeben",
    ask: "Stunden stimmen?",
    approve: "Freigeben",
    undo: "Woche freigegeben",
    loading: "Die Woche wird noch geladen.",
    reject: {
      label: "Ablehnen",
      placeholder: "Warum? Das sieht die Person.",
      undo: "Woche abgelehnt",
    },
  },
  why: {
    submitted: (who: string) =>
      `${who} hat die Woche eingereicht und wartet auf dich.`,
  },
  rejected: {
    eyebrow: "Woche zurückgegeben",
    fallback: "Bitte prüfen und neu einreichen.",
  },
  runaway: {
    eyebrow: "Timer läuft zu lange",
    keep: "Läuft noch",
    cut: (end?: string) => (end ? `Um ${end} beenden` : "Beenden"),
    undoKeep: "Timer läuft weiter",
    undoCut: (end?: string) =>
      end ? `Timer um ${end} beendet` : "Timer beendet",
    fallbackTitle: "Timer",
  },
  reminder: { eyebrow: "Timer-Erinnerung", fallbackTitle: "Timer starten?" },
  budget: {
    eyebrow: "Projektbudget",
    fallbackTitle: "Projekt",
  },
  read: "Gelesen",
  fallbackTitle: "Stundenzettel",
  week: (n: number) => `KW ${n}`,
  hours: (value: string) => `${value} Std. gebucht`,
};

/** Time rows this card draws as rows to read (their role comes from the server). */
const NOTICES = [
  "time_rejected",
  "time_runaway",
  "time_budget",
  "time_reminder",
];

const isWeek = (item: InboxItem) =>
  item.kind === "time_submitted" && !!item.week;
const isNotice = (item: InboxItem) => NOTICES.includes(item.kind);

function groupKey(item: InboxItem) {
  return isWeek(item) || isNotice(item) ? item.card : null;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  const navigate = useNavigate();
  const { zone } = useTimeSettings();
  const weeks = items.filter(isWeek);
  const sheets = useQueries({
    queries: weeks.map((item) => ({
      ...opQuery("time.week", {
        actor: item.weekActor ?? undefined,
        week: item.week ?? "",
      }),
    })),
  });

  const markRead = (item: InboxItem): CardOption => ({
    label: text.read,
    swipe: "right",
    run: () =>
      actions.run({
        name: "inbox.clear",
        input: { id: item.id, action: "read" },
        undoLabel: text.read,
      }),
  });
  const record = (
    item: InboxItem,
    eyebrow: string,
    title: string,
    options: CardOption[],
    open?: () => void,
  ): Card => ({
    key: item.card,
    type: "time",
    at: item.createdAt,
    eyebrow,
    title,
    open,
    options,
    items: [item],
  });

  const cards: Card[] = weeks.map((item, index): Card => {
    const week = item.week ?? "";
    const actor = item.weekActor ?? "";
    const sheet = sheets[index]?.data;
    const open = () =>
      void navigate({
        to: "/zeit",
        search: { tab: "team", week, person: actor || undefined },
      });
    return {
      key: item.card,
      type: "time",
      at: item.createdAt,
      eyebrow: text.submitted.eyebrow,
      title: item.title ?? text.fallbackTitle,
      from: actor ? { handle: actor, kind: "human" as const } : null,
      why: text.why.submitted(actor),
      body: sheet ? text.hours(duration(sheet.totalSeconds)) : undefined,
      ask: text.submitted.ask,
      meta: [text.week(weekNumber(week))],
      open,
      options: [
        {
          label: text.submitted.approve,
          tone: "primary",
          swipe: "right",
          run: () => {
            // Approves exactly the version that was shown.
            if (!sheet) throw new Error(text.submitted.loading);
            return actions.run({
              name: "time.approve",
              input: { actor, week, revision: sheet.revision },
              undoLabel: text.submitted.undo,
            });
          },
        },
      ],
      replies: [
        {
          label: text.submitted.reject.label,
          placeholder: text.submitted.reject.placeholder,
          maxLength: fieldLimits.timeRejectNote,
          run: (note) =>
            actions.run({
              name: "time.reject",
              input: { actor, week, note },
              undoLabel: text.submitted.reject.undo,
            }),
        },
      ],
      items: [item],
    };
  });

  for (const item of items.filter(isNotice)) {
    const meta = (item.meta ?? {}) as {
      suggestedEndAt?: string;
      startedAt?: string;
      elapsedMinutes?: number;
      taskTitle?: string | null;
      projectName?: string | null;
      projectSlug?: string;
      description?: string;
      threshold?: number;
      unit?: "hours" | "money";
      usedValue?: number;
      limitValue?: number;
      currency?: string;
    };
    const week = item.week ?? undefined;
    if (item.kind === "time_rejected")
      cards.push(
        record(
          item,
          text.rejected.eyebrow,
          `${text.week(weekNumber(item.week ?? ""))} · ${item.weekNote ?? text.rejected.fallback}`,
          [markRead(item)],
          () => void navigate({ to: "/zeit", search: { week } }),
        ),
      );
    else if (item.kind === "time_runaway") {
      const end = meta.suggestedEndAt
        ? clockTime(meta.suggestedEndAt, zone)
        : undefined;
      const resolve = (decision: "cut" | "keep", undoLabel: string) =>
        actions.run({
          name: "time.resolve_runaway",
          input: {
            id: item.timeEntryId ?? undefined,
            decision,
            ...(decision === "cut" && meta.suggestedEndAt
              ? { end: meta.suggestedEndAt }
              : {}),
          },
          undoLabel,
        });
      const title =
        meta.taskTitle ||
        meta.description ||
        meta.projectName ||
        item.title ||
        text.runaway.fallbackTitle;
      const since = [
        meta.startedAt && `seit ${clockTime(meta.startedAt, zone)}`,
        meta.elapsedMinutes && `${duration(meta.elapsedMinutes * 60)} Std.`,
      ]
        .filter(Boolean)
        .join(" · ");
      cards.push(
        record(
          item,
          text.runaway.eyebrow,
          since ? `${title} · ${since}` : title,
          [
            {
              label: text.runaway.keep,
              swipe: "right",
              undo: "none",
              run: () => resolve("keep", text.runaway.undoKeep),
            },
            ...(item.timeEntryId
              ? [
                  {
                    label: text.runaway.cut(end),
                    swipe: "left" as const,
                    undo: "none" as const,
                    run: () => resolve("cut", text.runaway.undoCut(end)),
                  },
                ]
              : []),
          ],
          () => void navigate({ to: "/zeit" }),
        ),
      );
    } else if (item.kind === "time_budget") {
      const used =
        meta.usedValue != null && meta.limitValue != null
          ? meta.unit === "money"
            ? `${money(meta.usedValue, meta.currency)} von ${money(meta.limitValue, meta.currency)}`
            : `${decimal(meta.usedValue)} von ${decimal(meta.limitValue)} Std.`
          : undefined;
      const slug = meta.projectSlug;
      cards.push(
        record(
          item,
          text.budget.eyebrow,
          [
            `${meta.projectName ?? item.title ?? text.budget.fallbackTitle} · ${meta.threshold ?? 0} %`,
            used,
          ]
            .filter(Boolean)
            .join(" · "),
          [markRead(item)],
          slug
            ? () => void navigate({ to: "/projekte/$slug", params: { slug } })
            : undefined,
        ),
      );
    } else
      cards.push(
        record(
          item,
          text.reminder.eyebrow,
          item.title ?? text.reminder.fallbackTitle,
          [markRead(item)],
          () => void navigate({ to: "/zeit" }),
        ),
      );
  }
  return cards;
}

export const cardType: CardType = { id: "time", groupKey, useCards };
