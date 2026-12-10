import type { Card } from "./contract";

/**
 * The one order of the pile. First what an agent is stopped on until this
 * person acts (a key request, an approval, a takeover, a credential, a
 * question: a card with `waiting`; only a terminal-only prompt is not), the
 * earliest deadline first. Then what people want before what agents want,
 * and a draft (one or a bundle) after everything an agent is blocked on;
 * inside each, the earlier deadline first, then the older arrival. Never by
 * any other kind: a kind is something the stack does not know.
 */
export function compareCards(a: Card, b: Card) {
  const waits = (card: Card) => (card.waiting ? 0 : 1);
  if (waits(a) !== waits(b)) return waits(a) - waits(b);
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
  const lead = first && cards.some((card) => card.key === first) ? [first] : [];
  const keys = session?.keys.filter((key) => key !== first) ?? [];
  const ordered = [...lead, ...keys];
  const queue = reconcile(ordered, cards);
  const present = new Set(cards.map((card) => card.key));
  const now = [
    ...ordered.filter((key) => present.has(key) || held.has(key)),
    ...queue.map((card) => card.key).filter((key) => !ordered.includes(key)),
  ];
  const late = session
    ? now.filter(
        (key) =>
          session.late.includes(key) ||
          (!session.keys.includes(key) && key !== first),
      )
    : [];
  const same =
    session &&
    now.join() === session.keys.join() &&
    late.join() === session.late.join();
  const next =
    (session || now.length) && !same ? { keys: now, late } : undefined;
  return { queue, next, placed: lead.length > 0 };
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
