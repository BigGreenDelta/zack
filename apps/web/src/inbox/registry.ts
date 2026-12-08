/// <reference types="vite/client" />
import { useActors } from "../shell/data";
import { isRecord, type Roster } from "./classify";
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

/**
 * How many cards wait for a person: what the counter and the badge show.
 * Records (see `classify.ts`) are not waiting and are not counted.
 */
export function countCards(items: readonly InboxItem[], roster: Roster) {
  return new Set(
    items
      .filter((item) => !isRecord(item, roster))
      .map(cardKeyOf)
      .filter(Boolean),
  ).size;
}

/** Every card of every type. The registry is constant, so the hooks never change order. */
export function useAllCards(items: InboxItem[], env: CardEnv): Card[] {
  const { byHandle } = useActors();
  const cards: Card[] = [];
  // biome-ignore lint/correctness/useHookAtTopLevel: the list of card types is a constant
  for (const type of cardTypes) cards.push(...type.useCards(items, env));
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
