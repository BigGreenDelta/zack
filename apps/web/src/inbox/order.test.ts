import { expect, it } from "vitest";
import type { Card } from "./contract";
import { compareCards, reconcile } from "./order";

const card = (
  key: string,
  at: string,
  due?: string,
  kind: "human" | "agent" = "human",
) =>
  ({
    key,
    from: { handle: key, kind },
    at,
    due,
    type: "t",
    options: [],
    items: [],
  }) as unknown as Card;

const keys = (cards: Card[]) => cards.toSorted(compareCards).map((c) => c.key);

it("puts what people want before what agents want", () => {
  expect(
    keys([
      card("agent-early", "2026-12-08T07:00:00Z", "2026-12-08", "agent"),
      card("person-late", "2026-12-08T10:00:00Z"),
    ]),
  ).toEqual(["person-late", "agent-early"]);
});

it("orders inside a sender kind by deadline, then arrival", () => {
  expect(
    keys([
      card("late", "2026-12-08T08:00:00Z", "2026-12-09T10:00:00Z"),
      card("none", "2026-12-08T07:00:00Z"),
      card("soon", "2026-12-08T09:00:00Z", "2026-12-08T12:00:00Z"),
      card("none-newer", "2026-12-08T09:30:00Z"),
    ]),
  ).toEqual(["soon", "late", "none", "none-newer"]);
});

it("keeps a colleague's earlier deadline above a later approval", () => {
  expect(
    keys([
      card("approval", "2026-12-08T10:00:00Z", "2026-12-10"),
      card("task", "2026-12-08T08:00:00Z", "2026-12-09"),
    ]),
  ).toEqual(["task", "approval"]);
});

it("lets new cards join the end and drops removed ones", () => {
  const a = card("a", "2026-12-08T08:00:00Z");
  const b = card("b", "2026-12-08T09:00:00Z");
  const c = card("c", "2026-12-08T07:00:00Z");
  expect(reconcile(["b", "a", "gone"], [a, b, c]).map((x) => x.key)).toEqual([
    "b",
    "a",
    "c",
  ]);
});

it("never puts an agent's drafts between what agents are blocked on", () => {
  const draft = {
    ...card("burst", "2026-12-08T06:00:00Z", "2026-12-08", "agent"),
    draft: true,
  } as Card;
  expect(
    keys([
      draft,
      card("takeover", "2026-12-08T09:00:00Z", "2026-12-10T09:00:00Z", "agent"),
      card("key", "2026-12-08T09:05:00Z", "2026-12-10T09:05:00Z", "agent"),
      card("person", "2026-12-08T10:00:00Z"),
    ]),
  ).toEqual(["person", "takeover", "key", "burst"]);
});
