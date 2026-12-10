import { digestLineWaits } from "@zack/core/inbox-cards";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import { DigestBody } from "../InboxDigest";
import type { InboxItem } from "../model";

/**
 * The daily wiki digest: suggestions to apply, drafts to publish, pages to
 * confirm and projects that went to sleep, each line settled in place. It
 * waits in the pile while a line is open and sits under Notiert once all are
 * settled (inbox-cards.ts decides). All German text of this card is in this
 * file and in InboxDigest.tsx.
 */

const text = {
  eyebrow: "Gedächtnis",
  title: (open: number) =>
    open === 1 ? "1 Punkt im Wiki" : `${open} Punkte im Wiki`,
  hints: (count: number) =>
    count === 1 ? "Wiki: 1 Hinweis" : `Wiki: ${count} Hinweise`,
  settled: "Wiki: alles erledigt",
  ask: "Übernehmen, freigeben oder bestätigen, direkt in der Karte.",
  done: "Erledigt",
  undo: "Tagesübersicht erledigt",
};

function groupKey(item: InboxItem) {
  return item.kind === "memory_digest" && item.memoryDigestId
    ? item.card
    : null;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  return items
    .filter((item) => groupKey(item))
    .map((item) => {
      const lines = item.digestLines ?? [];
      const open = lines.filter(digestLineWaits).length;
      const hints = lines.filter(
        (line) => !line.resolved && line.kind !== "more",
      ).length;
      return {
        key: item.card,
        type: "memory_digest",
        at: item.createdAt,
        eyebrow: text.eyebrow,
        title: open
          ? text.title(open)
          : hints
            ? text.hints(hints)
            : text.settled,
        body: item.digestSummary ?? undefined,
        ask: open ? text.ask : undefined,
        detail: <DigestBody item={item} />,
        options: [
          {
            label: text.done,
            swipe: "right" as const,
            run: () =>
              actions.run({
                name: "inbox.clear",
                input: { id: item.id, action: "done" },
                undoLabel: text.undo,
              }),
          },
        ],
        items: [item],
      };
    });
}

export const cardType: CardType = {
  id: "memory_digest",
  groupKey,
  useCards,
};
