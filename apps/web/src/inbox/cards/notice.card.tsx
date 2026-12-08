import { openSettings } from "../../settings/Settings";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A notice from the background AI to the owner: up to three sentences, to be
 * read, nothing to decide. It sits in the Notiert list; its row opens the
 * settings or marks the notice read. All German text of this card is in
 * this file.
 */

const text = {
  eyebrow: "Hinweis",
  fallbackTitle: "Hinweis zur KI",
  read: "Gelesen",
  undo: "Gelesen",
};

function groupKey(item: InboxItem) {
  return item.kind === "notice" ? `notice:${item.id}` : null;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  return items
    .filter((item) => item.kind === "notice")
    .map((item) => ({
      key: `notice:${item.id}`,
      type: "notice",
      at: item.createdAt,
      eyebrow: text.eyebrow,
      title: item.title ?? text.fallbackTitle,
      group: "noted" as const,
      open: openSettings,
      options: [
        {
          label: text.read,
          swipe: "right" as const,
          run: () =>
            actions.run({
              name: "inbox.clear",
              input: { id: item.id, action: "read" },
              undoLabel: text.undo,
            }),
        },
      ],
      items: [item],
    }));
}

export const cardType: CardType = { id: "notice", groupKey, useCards };
