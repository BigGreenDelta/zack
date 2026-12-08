import { openSettings } from "../../settings/Settings";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * "Bereiche prüfen": the one-time hint to the owner which areas of Zack stay
 * on. Nobody waits for it, so it is a Notiert row, never a blocker: the row
 * opens the settings, "Erledigt" sets it aside. All German text of this card
 * is in this file.
 */

const text = {
  eyebrow: "Einrichtung",
  title:
    "Bereiche prüfen: Zeit, Wiki, Ideen und Agent-Ausführung sind empfohlen, die übrigen kannst du ausschalten.",
  done: "Erledigt",
  undo: "Bereiche erledigt",
};

function groupKey(item: InboxItem) {
  return item.reviewAreas ? `areas:${item.id}` : null;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  return items
    .filter((item) => item.reviewAreas)
    .map((item) => ({
      key: `areas:${item.id}`,
      type: "areas",
      at: item.createdAt,
      eyebrow: text.eyebrow,
      title: text.title,
      group: "noted" as const,
      open: openSettings,
      options: [
        {
          label: text.done,
          swipe: "right" as const,
          run: () =>
            actions.run({
              name: "inbox.clear",
              input: { id: item.id, action: "seen" },
              undoLabel: text.undo,
            }),
        },
      ],
      items: [item],
    }));
}

export const cardType: CardType = { id: "areas", groupKey, useCards };
