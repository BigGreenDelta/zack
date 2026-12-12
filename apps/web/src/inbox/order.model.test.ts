import { deepStrictEqual, strictEqual } from "node:assert";
import { it } from "vitest";
import type { Card } from "./contract";
import { pile, type Session } from "./order";

// The only persistent state in pile is the order and which arrivals are late.
// Explore to closure, including a refetch that omits any pending writes.
const cards: Card[] = ["c", "b", "a"].map((key) => ({
  key,
  type: "request",
  title: key,
  eyebrow: "",
  items: [],
  options: [],
  at: "2026-12-12T09:00:00Z",
}));
const subsets = <T>(xs: T[]) =>
  Array.from({ length: 2 ** xs.length }, (_, mask) =>
    xs.filter((_, index) => mask & (1 << index)),
  );

// All ordered subsets, including a server returning the same rows in a new order.
function snapshots(rows: Card[]): Card[][] {
  return [
    [],
    ...rows.flatMap((row) =>
      snapshots(rows.filter((other) => other !== row)).map((tail) => [
        row,
        ...tail,
      ]),
    ),
  ];
}

it("checks every reachable three-card Inbox session and every next refetch", () => {
  const states = new Map<string, Session | null>([["null", null]]);
  const responses = snapshots(cards);
  let transitions = 0;
  for (const before of states.values()) {
    const prior = before?.keys ?? [];
    for (const pending of subsets(prior)) {
      const held = new Set(pending);
      for (const rows of responses) {
        const present = rows.map((c) => c.key);
        for (const first of [undefined, "a", "b", "c"]) {
          const { queue, next, placed } = pile(before, rows, first, held);
          const after = next ?? before;
          const keys = after?.keys ?? [];
          const target =
            first && present.includes(first) && !held.has(first)
              ? first
              : undefined;
          const context = JSON.stringify({
            before,
            pending,
            present,
            first,
            after,
          });
          strictEqual(placed, !!target, context);
          if (target) strictEqual(keys[0], target, context);
          // Exactly the server rows plus reserved slots. Surviving cards
          // precede new ones, in their original relative order, except the link.
          deepStrictEqual(
            keys.toSorted(),
            [...new Set([...pending, ...present])].sort(),
            context,
          );
          deepStrictEqual(
            queue.map((c) => c.key),
            keys.filter((k) => present.includes(k)),
            context,
          );
          const survivors = prior.filter(
            (k) => k !== target && keys.includes(k),
          );
          const arrivals = present
            .filter((k) => k !== target && !prior.includes(k))
            .sort();
          deepStrictEqual(
            keys.filter((k) => k !== target),
            [...survivors, ...arrivals],
            context,
          );
          for (const k of keys) {
            const late =
              !!before &&
              k !== target &&
              (!prior.includes(k) || before.late.includes(k));
            strictEqual(after?.late.includes(k), late, context);
          }
          strictEqual(
            pile(after, rows, undefined, held).next,
            undefined,
            context,
          );
          states.set(JSON.stringify(after), after);
          transitions++;
        }
      }
    }
  }
  deepStrictEqual(
    { states: states.size, transitions },
    { states: 50, transitions: 17792 },
  );
});
