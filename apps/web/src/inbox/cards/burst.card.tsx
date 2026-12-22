import { useQueries } from "@tanstack/react-query";
import { isBurstCard } from "@zack/core/inbox-cards";
import { useRef, useState } from "react";
import { useFormat, useT } from "../../i18n";
import { opQuery } from "../../lib/api";
import { useActors } from "../../shell/data";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";
import { PickList } from "../PickList";

/**
 * A batch of drafts one agent made for this person in one go: one card, like
 * a harvest. Which rows belong together is the server's `card` key
 * (packages/core/src/inbox-cards.ts); this file draws it. The person sees who
 * made them, how many and from what, looks through them in place, takes all,
 * takes the ticked ones or discards the rest. Every write is the ordinary
 * `task.approve` / `task.reject`, chained so that one Z takes the whole step
 * back. Its words are in the webInbox catalogue.
 */

const day: Intl.DateTimeFormatOptions = {
  day: "numeric",
  month: "numeric",
  timeZone: "Europe/Berlin",
};
const clock: Intl.DateTimeFormatOptions = {
  hour: "2-digit",
  minute: "2-digit",
  timeZone: "Europe/Berlin",
};
const PREVIEW = 3;

function groupKey(item: InboxItem) {
  return isBurstCard(item.card) ? item.card : null;
}

function useCards(items: InboxItem[]): Card[] {
  const t = useT();
  const format = useFormat();
  const actions = useTaskActions();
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

  const used = new Set<string>();
  return [...groups].map(([serverKey, group]) => {
    const rows = [...group].sort((a, b) =>
      a.createdAt < b.createdAt ? -1 : a.createdAt > b.createdAt ? 1 : 0,
    );
    const prior = rows
      .map((row) => keys.current.get(row.id))
      .find(
        (candidate): candidate is string => !!candidate && !used.has(candidate),
      );
    let key =
      prior ??
      (!used.has(serverKey) ? serverKey : `${serverKey}:${rows[0].id}`);
    for (let suffix = 1; used.has(key); suffix++) {
      key = `${serverKey}:${rows[0].id}:${suffix}`;
    }
    used.add(key);
    for (const row of rows) keys.current.set(row.id, key);
    const [first] = rows;
    const who = first.from ?? "";
    const sender = actors.byHandle.get(who);
    const source = sources[sourceIds.indexOf(first.sourceId ?? "")]?.data;
    const when = rows.map((row) => new Date(row.createdAt));
    const startsAt = when[0];
    const endsAt = when[when.length - 1];
    const from = format.date(startsAt, clock);
    const to = format.date(endsAt, clock);
    const origin = source
      ? t("webInbox.fromSource", {
          title: source.title,
          day: format.date(source.occurredAt, day),
        })
      : from === to
        ? t("webInbox.proposedAt", {
            day: format.date(startsAt, day),
            time: from,
          })
        : t("webInbox.proposedBetween", {
            day: format.date(startsAt, day),
            from,
            to,
          });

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
        undoLabel: t("webInbox.draftsAccepted", { count: part.length }),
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
        undoLabel: t("webInbox.draftsDiscarded", { count: part.length }),
      });
    };

    const options: CardOption[] = partial
      ? [
          {
            label: t("webInbox.acceptCount", { count: chosen.length }),
            hint: t("webInbox.restStays"),
            tone: "primary",
            swipe: "right",
            rows: chosen,
            run: () => approve(chosen),
          },
          {
            label: t("webInbox.discardRest"),
            hint: t("webInbox.drafts", { count: rest.length }),
            tone: "danger",
            swipe: "left",
            arm: true,
            rows: rest,
            run: () => discard(rest),
          },
          {
            label: t("webInbox.clearSelection"),
            step: true,
            run: async () => setPicked((all) => ({ ...all, [key]: [] })),
          },
        ]
      : [
          {
            label: t("inbox.adoptAll"),
            hint: t("webInbox.tasks", { count: rows.length }),
            tone: "primary",
            swipe: "right",
            run: () => approve(rows),
          },
          {
            label: t("webInbox.discardAll"),
            hint: t("webInbox.drafts", { count: rows.length }),
            tone: "danger",
            swipe: "left",
            arm: true,
            run: () => discard(rows),
          },
        ];

    const detail = (
      <PickList
        key={key}
        rows={rows}
        ticked={ticked}
        hint={t("webInbox.burstHint")}
        sub={(row) =>
          [
            row.project,
            row.dueOn ? t("webInbox.due", { due: row.dueOn }) : null,
          ]
            .filter(Boolean)
            .join(" · ")
        }
        onPick={(ids) => setPicked((all) => ({ ...all, [key]: ids }))}
      />
    );

    return {
      key,
      type: "burst",
      at: first.createdAt,
      eyebrow: t("webInbox.draftsEyebrow"),
      chip: "draft",
      draft: true,
      from: who ? { handle: who, kind: sender?.kind ?? "agent" } : null,
      title: t("inbox.draftBundle", { count: rows.length, agent: who }),
      why: origin,
      body: [
        ...rows.slice(0, PREVIEW).map((row) => `• ${row.title}`),
        rows.length > PREVIEW
          ? t("webInbox.andMore", { count: rows.length - PREVIEW })
          : null,
      ]
        .filter(Boolean)
        .join("\n"),
      ask: partial
        ? t("webInbox.burstPicked", {
            count: chosen.length,
            rest: rest.length,
          })
        : t("webInbox.burstAsk"),
      options,
      detail,
      items: rows,
    } satisfies Card;
  });
}

export const cardType: CardType = { id: "burst", groupKey, useCards };
