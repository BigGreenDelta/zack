/// <reference types="vite/client" />
import { useActors } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import { isRecord } from "./classify";
import type { Card, CardEnv, CardType } from "./contract";
import type { InboxItem } from "./model";

/**
 * Every file `cards/*.card.tsx` that exports a `cardType` is a kind of card
 * in the stack. Adding a kind is adding one file; nothing else is edited.
 */
const modules = import.meta.glob<{ cardType: CardType }>("./cards/*.card.tsx", {
  eager: true,
});

/** In file-name order, so hooks run in the same order on every render. */
export const cardTypes: readonly CardType[] = Object.entries(modules)
  .sort(([a], [b]) => (a < b ? -1 : 1))
  .map(([, module]) => module.cardType);

/** The key of the card an inbox row belongs to; `null` when no type takes it. */
export function cardKeyOf(item: InboxItem) {
  for (const type of cardTypes) {
    const key = type.groupKey(item);
    if (key) return key;
  }
  return null;
}

/** Every card of every type. The registry is constant, so the hooks never change order. */
export function useAllCards(items: InboxItem[], env: CardEnv): Card[] {
  const { byHandle } = useActors();
  const actions = useTaskActions();
  const openTask = useOpenTask();
  const cards: Card[] = [];
  // biome-ignore lint/correctness/useHookAtTopLevel: the list of card types is a constant
  for (const type of cardTypes) cards.push(...type.useCards(items, env));
  // A row no card type knows is still shown, never silently dropped: its
  // title and a way to open its task, and one action to take note of it. It
  // is not a decision (the client cannot read what it would decide).
  for (const item of items) {
    if (cardKeyOf(item)) continue;
    const task = item.task;
    cards.push({
      key: `item:${item.id}`,
      type: "unknown",
      at: item.createdAt,
      eyebrow: item.kind,
      title: item.title ?? item.kind,
      group: "noted",
      from: item.from
        ? { handle: item.from, kind: item.fromKind ?? null }
        : null,
      open: task == null ? undefined : () => openTask(task),
      options: [
        {
          label: "Gesehen",
          run: () =>
            actions.run({
              name: "inbox.clear",
              input: { id: item.id, action: "seen" },
              undoLabel: "Gesehen",
            }),
        },
      ],
      items: [item],
    });
  }
  // A card of records only is "noted", not a blocker; a type may say so itself.
  return cards.map((card) => ({
    ...card,
    group:
      card.group ??
      (card.items.length && card.items.every((item) => isRecord(item, byHandle))
        ? "noted"
        : "pile"),
  }));
}

const idle: CardEnv = { pickAssignee: async () => undefined };

/** How many cards wait for a person: what the counter and the badge show. */
export function usePileCount(items: InboxItem[]) {
  const cards = useAllCards(items, idle);
  return new Set(
    cards.filter((card) => card.group !== "noted").map((card) => card.key),
  ).size;
}
