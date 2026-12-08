import { useNavigate } from "@tanstack/react-router";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A new or ended agent connection: to be read, nothing to decide. It sits in
 * the Notiert list; its row opens the agents page or marks it read. All
 * German text of this card is in this file.
 */

const text = {
  eyebrow: "Neuer Agent",
  fallbackTitle: "Ein Agent ist verbunden",
  read: "Gelesen",
  undo: "Gelesen",
};

function groupKey(item: InboxItem) {
  return item.kind === "agent_connected" ? `agent_connected:${item.id}` : null;
}

function useCards(items: InboxItem[]): Card[] {
  const actions = useTaskActions();
  const navigate = useNavigate();
  return items
    .filter((item) => item.kind === "agent_connected")
    .map((item) => ({
      key: `agent_connected:${item.id}`,
      type: "agent_connected",
      at: item.createdAt,
      eyebrow: text.eyebrow,
      title: item.title ?? text.fallbackTitle,
      group: "noted" as const,
      open: () => void navigate({ to: "/agents" }),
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

export const cardType: CardType = {
  id: "agent_connected",
  groupKey,
  useCards,
};
