import { useQueries } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { opQuery } from "../../lib/api";
import { useTaskActions } from "../../tasks/actions";
import { duration, weekNumber } from "../../time/model";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * Timesheet weeks. A colleague submitted a week and waits for the owner: a
 * decision (approve, or reject with a reason). A rejected week is not a
 * decision but a job; its card has one option that opens the week. All
 * German text of these cards is in this file.
 */

const text = {
  submitted: {
    eyebrow: "Woche freigeben",
    ask: "Stunden stimmen?",
    approve: "Freigeben",
    undo: "Woche freigegeben",
    reject: {
      label: "Ablehnen",
      placeholder: "Warum? Das sieht die Person.",
      undo: "Woche abgelehnt",
    },
  },
  rejected: {
    eyebrow: "Woche abgelehnt",
    ask: "Bitte überarbeiten und neu einreichen.",
    open: "Woche öffnen",
    undo: "Gelesen",
  },
  why: {
    submitted: (who: string) =>
      `${who} hat die Woche eingereicht und wartet auf dich.`,
    rejected: "Du hast diese Woche abgelehnt. Sie braucht eine Überarbeitung.",
  },
  fallbackTitle: "Stundenzettel",
  week: (n: number) => `KW ${n}`,
  hours: (value: string) => `${value} Std. gebucht`,
};

const isWeek = (item: InboxItem) =>
  (item.kind === "time_submitted" || item.kind === "time_rejected") &&
  !!item.week;

function groupKey(item: InboxItem) {
  return isWeek(item) ? `time:${item.id}` : null;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  const navigate = useNavigate();
  const weeks = items.filter(isWeek);
  const sheets = useQueries({
    queries: weeks.map((item) => ({
      ...opQuery("time.week", {
        actor: item.weekActor ?? undefined,
        week: item.week ?? "",
      }),
      enabled: item.kind === "time_submitted",
    })),
  });

  return weeks.map((item, index): Card => {
    const week = item.week ?? "";
    const actor = item.weekActor ?? "";
    const submitted = item.kind === "time_submitted";
    const total = sheets[index]?.data?.totalSeconds;
    const open = () =>
      void navigate({
        to: "/zeit",
        search: {
          tab: submitted ? "team" : "woche",
          week,
          person: actor || undefined,
        },
      });
    const base = {
      key: `time:${item.id}`,
      type: "time",
      at: item.createdAt,
      title: item.title ?? text.fallbackTitle,
      from: actor ? { handle: actor, kind: "human" as const } : null,
      why: submitted ? text.why.submitted(actor) : text.why.rejected,
      meta: [text.week(weekNumber(week))],
      open,
      items: [item],
    };
    if (!submitted)
      return {
        ...base,
        tier: 2,
        eyebrow: text.rejected.eyebrow,
        body: item.weekNote ?? undefined,
        ask: text.rejected.ask,
        options: [
          {
            label: text.rejected.open,
            tone: "primary",
            swipe: "right",
            run: async () => {
              open();
              await actions.run({
                name: "inbox.clear",
                input: { id: item.id, action: "opened" },
                undoLabel: text.rejected.undo,
              });
            },
          },
        ],
      };
    return {
      ...base,
      tier: 0,
      eyebrow: text.submitted.eyebrow,
      body: total === undefined ? undefined : text.hours(duration(total)),
      ask: text.submitted.ask,
      options: [
        {
          label: text.submitted.approve,
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              name: "time.approve",
              input: { actor, week },
              undoLabel: text.submitted.undo,
            }),
        },
      ],
      replies: [
        {
          label: text.submitted.reject.label,
          placeholder: text.submitted.reject.placeholder,
          maxLength: 600,
          run: (note) =>
            actions.run({
              name: "time.reject",
              input: { actor, week, note },
              undoLabel: text.submitted.reject.undo,
            }),
        },
      ],
    };
  });
}

export const cardType: CardType = { id: "time", groupKey, useCards };
