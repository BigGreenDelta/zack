import type { Card } from "./contract";

/**
 * The one order of the stack. What people want comes before what agents
 * want. Inside each, what blocks someone else comes first (an agent waiting
 * for an answer or an approval, a colleague waiting for a week to be
 * approved), then what is due, then the rest. Inside a tier the earlier
 * deadline goes first, then the older arrival. Never by kind: a kind is
 * something the stack does not know.
 */
export function compareCards(a: Card, b: Card) {
  // People before agents: what a colleague wants matters most.
  const from = (card: Card) => (card.from?.kind === "agent" ? 1 : 0);
  if (from(a) !== from(b)) return from(a) - from(b);
  if (a.tier !== b.tier) return a.tier - b.tier;
  if (a.due !== b.due) {
    if (!a.due) return 1;
    if (!b.due) return -1;
    if (a.due !== b.due) return a.due < b.due ? -1 : 1;
  }
  if (a.at !== b.at) return a.at < b.at ? -1 : 1;
  return a.key < b.key ? -1 : a.key > b.key ? 1 : 0;
}

/**
 * Keeps the order a person is working in. Cards already in `order` keep
 * their place, cards that arrived since join the end (sorted among
 * themselves), cards that left are dropped. Nothing moves under the hands.
 */
export function reconcile(order: readonly string[], cards: readonly Card[]) {
  const byKey = new Map(cards.map((card) => [card.key, card]));
  const kept = order.filter((key) => byKey.has(key));
  const known = new Set(kept);
  const fresh = cards
    .filter((card) => !known.has(card.key))
    .toSorted(compareCards)
    .map((card) => card.key);
  return [...kept, ...fresh].map((key) => byKey.get(key) as Card);
}
