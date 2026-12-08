import { openSettings } from "../../settings/Settings";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * "Bereiche prüfen": the one-time question to the owner which areas of Zack
 * stay on. The server marks the row (`reviewAreas`); the card opens the
 * settings or is set aside. All German text of this card is in this file.
 */

const text = {
  eyebrow: "Einrichtung",
  title: "Bereiche prüfen",
  why: "Wir empfehlen Zeit, Wiki, Ideen und Agent-Ausführung.",
  ask: "Die übrigen Bereiche kannst du in den Einstellungen ausschalten.",
  open: "Einstellungen öffnen",
  done: "Erledigt",
  undo: { opened: "Bereiche geprüft", done: "Bereiche erledigt" },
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
      why: text.why,
      ask: text.ask,
      open: openSettings,
      options: [
        {
          label: text.open,
          tone: "primary",
          swipe: "right",
          run: async () => {
            openSettings();
            await actions.run({
              name: "inbox.clear",
              input: { id: item.id, action: "opened" },
              undoLabel: text.undo.opened,
            });
          },
        },
        {
          label: text.done,
          swipe: "left",
          run: () =>
            actions.run({
              name: "inbox.clear",
              input: { id: item.id, action: "seen" },
              undoLabel: text.undo.done,
            }),
        },
      ],
      items: [item],
    }));
}

export const cardType: CardType = { id: "areas", groupKey, useCards };
