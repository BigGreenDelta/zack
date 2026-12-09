import type { Card } from "./contract";

/**
 * The one order of the pile: what people want before what agents want, and a
 * draft (one or a bundle) after everything an agent is blocked on, so a
 * meeting's proposals never stand between a person and a question; inside
 * each, the earlier deadline first, then the older arrival. Never by any
 * other kind: a kind is something the stack does not know.
 */
export function compareCards(a: Card, b: Card) {
  const from = (card: Card) => (card.from?.kind === "agent" ? 1 : 0);
  if (from(a) !== from(b)) return from(a) - from(b);
  const proposal = (card: Card) =>
    card.draft || card.type === "burst" ? 1 : 0;
  if (proposal(a) !== proposal(b)) return proposal(a) - proposal(b);
  if (a.due !== b.due) {
    if (!a.due) return 1;
    if (!b.due) return -1;
    return a.due < b.due ? -1 : 1;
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
