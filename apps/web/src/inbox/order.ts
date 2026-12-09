import type { Card } from "./contract";

/**
 * The one order of the pile. First what an agent is stopped on until this
 * person acts (a key request, an approval, a credential, a question: a card
 * with `waiting`), the earliest deadline first. Then what people want before
 * what agents want; inside each, the earlier deadline first, then the older
 * arrival. Never by kind: a kind is something the stack does not know.
 */
export function compareCards(a: Card, b: Card) {
  const waits = (card: Card) => (card.waiting ? 0 : 1);
  if (waits(a) !== waits(b)) return waits(a) - waits(b);
  const from = (card: Card) => (card.from?.kind === "agent" ? 1 : 0);
  if (from(a) !== from(b)) return from(a) - from(b);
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

/**
 * The card an agent waits on that sits behind a card nobody waits on: one
 * that arrived while the person was working in the pile, so `reconcile` put
 * it at the end. The quiet line above the pile names it and brings it
 * forward on request; nothing moves by itself. Cards the person put back
 * (`skipped`) are not named again. The earliest deadline first.
 */
export function waitingBehind(
  queue: readonly Card[],
  skipped: ReadonlySet<string> = new Set(),
) {
  const idle = queue.findIndex((card) => !card.waiting);
  if (idle < 0) return undefined;
  return queue
    .slice(idle + 1)
    .filter((card) => card.waiting && !skipped.has(card.key))
    .toSorted(compareCards)[0];
}
