import { useQueries } from "@tanstack/react-query";
import { isBurstCard } from "@zack/core/inbox-cards";
import { useRef, useState } from "react";
import { opQuery } from "../../lib/api";
import { useActors } from "../../shell/data";
import { useOpenTask } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import { taskId } from "../../tasks/model";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A batch of drafts one agent made for this person in one go: one card, like
 * a harvest. Which rows belong together is the server's `card` key
 * (packages/core/src/inbox-cards.ts); this file draws it. The person sees who
 * made them, how many and from what, looks through them in place, takes all,
 * takes the ticked ones or discards the rest. Every write is the ordinary
 * `task.approve` / `task.reject`, chained so that one Z takes the whole step
 * back. All German text of this card is in this file.
 */

const text = {
  eyebrow: "Entwürfe",
  title: (count: number, who: string) => `${count} Entwürfe von @${who}`,
  from: (what: string) => `Vorgeschlagen ${what}.`,
  fromSource: (title: string, day: string) => `Aus „${title}“ vom ${day}.`,
  spanOf: (day: string, from: string, to: string) =>
    from === to
      ? `am ${day} um ${from} Uhr`
      : `am ${day}, ${from} bis ${to} Uhr`,
  more: (count: number) => `… und ${count} weitere`,
  ask: "Alle übernehmen oder erst durchsehen?",
  askPicked: (count: number, rest: number) =>
    `${count} ausgewählt, ${rest} weitere offen.`,
  all: "Alle auf den Plan setzen",
  allHint: (count: number) => `${count} Aufgaben`,
  discardAll: "Alle verwerfen",
  take: (count: number) => `${count} auf den Plan setzen`,
  takeHint: "Der Rest bleibt hier",
  discardRest: "Rest verwerfen",
  discardRestHint: (count: number) => `${count} Entwürfe`,
  clear: "Auswahl aufheben",
  detail: {
    pickAll: "Alle auswählen",
    pickNone: "Keine",
    open: "Öffnen",
    hint: "Hake an, was auf deinen Plan soll. Mit Space wählst du, mit 1 bis 3 entscheidest du.",
  },
  undo: {
    taken: (count: number) =>
      count === 1 ? "Entwurf übernommen" : `${count} Entwürfe übernommen`,
    discarded: (count: number) =>
      count === 1 ? "Entwurf verworfen" : `${count} Entwürfe verworfen`,
  },
};

const day = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "numeric",
  timeZone: "Europe/Berlin",
});
const clock = new Intl.DateTimeFormat("de-DE", {
  hour: "2-digit",
  minute: "2-digit",
  timeZone: "Europe/Berlin",
});
const PREVIEW = 3;

function groupKey(item: InboxItem) {
  return isBurstCard(item.card) ? item.card : null;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  const openTask = useOpenTask();
  const actors = useActors();
  // The ticked drafts of each batch, by row id.
  const [picked, setPicked] = useState<Record<string, string[]>>({});
  // A batch keeps the key it first had while it shrinks, so that taking some
  // of it does not make the card jump to the back of the pile.
  const keys = useRef(new Map<string, string>());

  const groups = new Map<string, InboxItem[]>();
  for (const item of items) {
    const key = groupKey(item);
    if (key) groups.set(key, [...(groups.get(key) ?? []), item]);
  }
  const sourceIds = [
    ...new Set(
      [...groups.values()].flatMap(([row]) =>
        row.sourceId ? [row.sourceId] : [],
      ),
    ),
  ];
  const sources = useQueries({
    queries: sourceIds.map((id) => opQuery("source.get", { id })),
  });

  return [...groups].map(([serverKey, group]) => {
    const rows = [...group].sort((a, b) =>
      a.createdAt < b.createdAt ? -1 : a.createdAt > b.createdAt ? 1 : 0,
    );
    const key =
      rows.map((row) => keys.current.get(row.id)).find(Boolean) ?? serverKey;
    for (const row of rows) keys.current.set(row.id, key);
    const [first] = rows;
    const who = first.from ?? "";
    const sender = actors.byHandle.get(who);
    const source = sources[sourceIds.indexOf(first.sourceId ?? "")]?.data;
    const when = rows.map((row) => new Date(row.createdAt));
    const startsAt = when[0];
    const endsAt = when[when.length - 1];
    const origin = source
      ? text.fromSource(source.title, day.format(new Date(source.occurredAt)))
      : text.from(
          text.spanOf(
            day.format(startsAt),
            clock.format(startsAt),
            clock.format(endsAt),
          ),
        );

    const ticked = new Set(picked[key] ?? []);
    const chosen = rows.filter((row) => ticked.has(row.id));
    const rest = rows.filter((row) => !ticked.has(row.id));
    const partial = chosen.length > 0 && chosen.length < rows.length;

    const approve = (part: InboxItem[]) => {
      const [lead, ...others] = part;
      return actions.run({
        name: "task.approve",
        input: { id: lead.task as number },
        chain: others.map((row) => ({
          name: "task.approve" as const,
          input: { id: row.task as number },
        })),
        undoLabel: text.undo.taken(part.length),
      });
    };
    const discard = (part: InboxItem[]) => {
      const [lead, ...others] = part;
      return actions.run({
        name: "task.reject",
        input: { id: lead.task as number },
        chain: others.map((row) => ({
          name: "task.reject" as const,
          input: { id: row.task as number },
        })),
        undoLabel: text.undo.discarded(part.length),
      });
    };

    const options: CardOption[] = partial
      ? [
          {
            label: text.take(chosen.length),
            hint: text.takeHint,
            tone: "primary",
            swipe: "right",
            rows: chosen,
            run: () => approve(chosen),
          },
          {
            label: text.discardRest,
            hint: text.discardRestHint(rest.length),
            tone: "danger",
            swipe: "left",
            arm: true,
            rows: rest,
            run: () => discard(rest),
          },
          {
            label: text.clear,
            step: true,
            run: async () => setPicked((all) => ({ ...all, [key]: [] })),
          },
        ]
      : [
          {
            label: text.all,
            hint: text.allHint(rows.length),
            tone: "primary",
            swipe: "right",
            run: () => approve(rows),
          },
          {
            label: text.discardAll,
            hint: text.discardRestHint(rows.length),
            tone: "danger",
            swipe: "left",
            arm: true,
            run: () => discard(rows),
          },
        ];

    const toggle = (id: string) =>
      setPicked((all) => {
        const now = new Set(all[key] ?? []);
        if (now.has(id)) now.delete(id);
        else now.add(id);
        return { ...all, [key]: [...now] };
      });

    const detail = (
      <div key={key} className="grid gap-2">
        <p className="text-meta text-text-2">{text.detail.hint}</p>
        <div className="flex gap-2">
          <button
            type="button"
            className="press min-h-9 rounded-control px-2 text-meta font-semibold text-strom outline-none focus-visible:outline-2 focus-visible:outline-strom"
            onClick={() =>
              setPicked((all) => ({ ...all, [key]: rows.map((row) => row.id) }))
            }
          >
            {text.detail.pickAll}
          </button>
          <button
            type="button"
            className="press min-h-9 rounded-control px-2 text-meta font-semibold text-text-2 outline-none focus-visible:outline-2 focus-visible:outline-strom"
            onClick={() => setPicked((all) => ({ ...all, [key]: [] }))}
          >
            {text.detail.pickNone}
          </button>
        </div>
        <ul className="grid">
          {rows.map((row) => (
            <li
              key={row.id}
              className="flex min-h-11 items-center gap-2 border-t border-line/60 first:border-t-0"
            >
              <label className="flex min-w-0 flex-1 items-center gap-2 py-1.5">
                <input
                  type="checkbox"
                  data-inbox-choice
                  checked={ticked.has(row.id)}
                  onChange={() => toggle(row.id)}
                />
                <span className="min-w-0">
                  <span className="block text-[15px] leading-5 text-text">
                    {row.title}
                  </span>
                  <span className="block truncate text-meta text-text-2">
                    {[row.project, row.dueOn ? `Fällig ${row.dueOn}` : null]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                </span>
              </label>
              {row.task != null && (
                <button
                  type="button"
                  className="press min-h-9 shrink-0 rounded-control px-2 text-meta font-semibold text-text-2 outline-none focus-visible:outline-2 focus-visible:outline-strom"
                  onClick={() => openTask(row.task as number)}
                >
                  {text.detail.open} · {taskId(row.task)}
                </button>
              )}
            </li>
          ))}
        </ul>
      </div>
    );

    return {
      key,
      type: "burst",
      at: first.createdAt,
      eyebrow: text.eyebrow,
      chip: "draft",
      draft: true,
      from: who ? { handle: who, kind: sender?.kind ?? "agent" } : null,
      title: text.title(rows.length, who),
      why: origin,
      body: [
        ...rows.slice(0, PREVIEW).map((row) => `• ${row.title}`),
        rows.length > PREVIEW ? text.more(rows.length - PREVIEW) : null,
      ]
        .filter(Boolean)
        .join("\n"),
      ask: partial ? text.askPicked(chosen.length, rest.length) : text.ask,
      options,
      detail,
      items: rows,
    } satisfies Card;
  });
}

export const cardType: CardType = { id: "burst", groupKey, useCards };
