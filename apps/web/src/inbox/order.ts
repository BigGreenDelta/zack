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
 * The pile in the order the person works in. Until an order is kept, the
 * first cards shown fix it (`fixed`, to keep at once): from then on a card
 * that arrives joins the end, even before the person's first action. A
 * focused card (`first`) leads, also when it arrives after the rest.
 */
export function pile(
  order: readonly string[] | null,
  cards: readonly Card[],
  first?: string,
) {
  const queue = reconcile(order ?? (first ? [first] : []), cards);
  const fixed =
    order === null && queue.length
      ? [...new Set([...(first ? [first] : []), ...queue.map((c) => c.key)])]
      : undefined;
  return { queue, fixed };
}

/**
 * A card an agent waits on that arrived after the order was set and so sits
 * behind a card it would sort before: behind one nobody waits on, or behind
 * one with a later deadline. The quiet line above the pile names it and
 * brings it forward on request; nothing moves by itself. Not the card the
 * person is on (`current`), not one they put back (`skipped`). The earliest
 * deadline first.
 */
export function waitingBehind(
  queue: readonly Card[],
  skipped: ReadonlySet<string> = new Set(),
  current?: string,
) {
  return queue
    .filter(
      (card, index) =>
        card.waiting &&
        card.key !== current &&
        !skipped.has(card.key) &&
        queue.slice(0, index).some((ahead) => compareCards(ahead, card) > 0),
    )
    .toSorted(compareCards)[0];
}
