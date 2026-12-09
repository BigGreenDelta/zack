import { useNavigate } from "@tanstack/react-router";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A key grant ended and its values were fetched: to be read, nothing to
 * decide. The bundle's owner learns which values to change at the provider,
 * the approving person what their agent fetched. It sits in the Notiert
 * list; its row opens the key store or marks it read. Names only, never
 * values. All German text of this card is in this file.
 */

const text = {
  eyebrow: "Schlüssel",
  fallbackTitle: "Ein Schlüsselzugriff ist beendet",
  read: "Gelesen",
  undo: "Gelesen",
};

function groupKey(item: InboxItem) {
  return item.kind === "key_ended" ? item.card : null;
}

function detail(item: InboxItem) {
  const value = item.meta?.detail;
  return typeof value === "string" ? value : undefined;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  const navigate = useNavigate();
  return items
    .filter((item) => item.kind === "key_ended")
    .map((item) => ({
      key: item.card,
      type: "key_ended",
      at: item.createdAt,
      eyebrow: text.eyebrow,
      title: item.title ?? text.fallbackTitle,
      body: detail(item),
      open: () => void navigate({ to: "/schluessel" }),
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

export const cardType: CardType = { id: "key_ended", groupKey, useCards };
