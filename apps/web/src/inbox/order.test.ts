import { expect, it } from "vitest";
import type { Card } from "./contract";
import { compareCards, reconcile } from "./order";

const card = (
  key: string,
  tier: 0 | 1 | 2,
  at: string,
  due?: string,
  kind: "human" | "agent" = "human",
) =>
  ({
    key,
    from: { handle: key, kind },
    tier,
    at,
    due,
    type: "t",
    options: [],
    items: [],
  }) as unknown as Card;

it("puts what blocks someone first, then what is due, then the rest", () => {
  const cards = [
    card("rest", 2, "2026-12-08T08:00:00Z"),
    card("due", 1, "2026-12-08T09:00:00Z", "2026-12-09"),
    card("blocks", 0, "2026-12-08T10:00:00Z"),
  ];
  expect(cards.toSorted(compareCards).map((c) => c.key)).toEqual([
    "blocks",
    "due",
    "rest",
  ]);
});

it("orders inside a tier by deadline, then arrival", () => {
  const cards = [
    card("late", 0, "2026-12-08T08:00:00Z", "2026-12-09T10:00:00Z"),
    card("none", 0, "2026-12-08T07:00:00Z"),
    card("soon", 0, "2026-12-08T09:00:00Z", "2026-12-08T12:00:00Z"),
  ];
  expect(cards.toSorted(compareCards).map((c) => c.key)).toEqual([
    "soon",
    "late",
    "none",
  ]);
});

it("lets new cards join the end and never reorders the ones in hand", () => {
  const a = card("a", 2, "2026-12-08T08:00:00Z");
  const b = card("b", 2, "2026-12-08T09:00:00Z");
  const urgent = card("urgent", 0, "2026-12-08T12:00:00Z");
  const first = reconcile([], [a, b]);
  expect(first.map((c) => c.key)).toEqual(["a", "b"]);
  const next = reconcile(
    first.map((c) => c.key),
    [b, urgent, a],
  );
  expect(next.map((c) => c.key)).toEqual(["a", "b", "urgent"]);
  const left = reconcile(["a", "b", "urgent"], [urgent, b]);
  expect(left.map((c) => c.key)).toEqual(["b", "urgent"]);
});

it("puts what people want before what agents want", () => {
  const cards = [
    card("agent-blocks", 0, "2026-12-08T07:00:00Z", undefined, "agent"),
    card("person-rest", 2, "2026-12-08T09:00:00Z"),
    card("person-blocks", 0, "2026-12-08T10:00:00Z"),
  ];
  expect(cards.toSorted(compareCards).map((c) => c.key)).toEqual([
    "person-blocks",
    "person-rest",
    "agent-blocks",
  ]);
});
