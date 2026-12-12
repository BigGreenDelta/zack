import { compareCards } from "@zack/core/inbox-cards";
import type { Card } from "./contract";

export { compareCards };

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

/** The order of one Inbox session, and the cards that arrived after it was first set. */
export type Session = { keys: string[]; late: string[] };

/**
 * The pile in the session's order. The first cards shown set it; from then on
 * every reconcile is kept (`next`), so a refetch only drops cards that left and
 * appends the ones that arrived, which are `late`. `first` (a request link)
 * is brought to the top once its card is there (`placed`); it is not late.
 * A card whose write is in flight (`held`) is hidden from `cards` but keeps
 * its place and its arrival in the session until the write settles, so a
 * failed write brings it back where it was, not as new.
 */
export function pile(
  session: Session | null,
  cards: readonly Card[],
  first?: string,
  held: ReadonlySet<string> = new Set(),
) {
  const present = new Set(cards.map((card) => card.key));
  const lead =
    first && present.has(first) && !held.has(first) ? first : undefined;
  const keys = session?.keys ?? [];
  const ordered = lead ? [lead, ...keys.filter((key) => key !== lead)] : keys;
  const queue = reconcile(ordered, cards);
  const now = [
    ...ordered.filter((key) => present.has(key) || held.has(key)),
    ...queue.map((card) => card.key).filter((key) => !ordered.includes(key)),
  ];
  const late = session
    ? now.filter(
        (key) =>
          key !== lead &&
          (session.late.includes(key) || !session.keys.includes(key)),
      )
    : [];
  const same =
    session &&
    now.join() === session.keys.join() &&
    late.join() === session.late.join();
  const next =
    (session || now.length) && !same ? { keys: now, late } : undefined;
  return { queue, next, placed: !!lead };
}

/**
 * The session's order after the person rearranged the cards they see
 * (`keys`): a card whose write is in flight (`held`, not among them) keeps
 * its slot, the seen cards fill the others in their new order.
 */
export function rearrange(
  order: readonly string[],
  keys: readonly string[],
  held: ReadonlySet<string>,
) {
  // An undo can bring back a card already restored by a refetch.
  const rest = [...new Set(keys)];
  const kept = order.flatMap((key) =>
    held.has(key) && !keys.includes(key)
      ? [key]
      : rest.length
        ? [rest.shift() as string]
        : [],
  );
  return [...kept, ...rest];
}

/**
 * A card an agent waits on that arrived after the session's first order
 * (`late`) and sits behind a card it would sort before. The quiet line above
 * the pile names it and brings it forward on request; nothing moves by
 * itself. Not the card the person is on (`current`), not one they put back
 * (`skipped`). The earliest deadline first.
 */
export function waitingBehind(
  queue: readonly Card[],
  late: readonly string[],
  skipped: ReadonlySet<string> = new Set(),
  current?: string,
) {
  return queue
    .filter(
      (card, index) =>
        late.includes(card.key) &&
        card.waiting &&
        card.key !== current &&
        !skipped.has(card.key) &&
        queue.slice(0, index).some((ahead) => compareCards(ahead, card) > 0),
    )
    .toSorted(compareCards)[0];
}
