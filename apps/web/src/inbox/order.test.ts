import { expect, it } from "vitest";
import type { Card } from "./contract";
import { compareCards, pile, reconcile, waitingBehind } from "./order";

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

const waiting = (key: string, at: string, due: string) =>
  ({ ...card(key, at, due, "agent"), waiting: `@${key}` }) as Card;

it("puts what an agent waits on first, by deadline, above people and records", () => {
  expect(
    keys([
      card("digest", "2026-12-08T06:00:00Z"),
      card("colleague", "2026-12-08T07:00:00Z", "2026-12-08"),
      waiting("keys-late", "2026-12-08T08:00:00Z", "2026-12-09T10:00:00Z"),
      card(
        "agent-question",
        "2026-12-08T05:00:00Z",
        "2026-12-08T09:00:00Z",
        "agent",
      ),
      waiting("keys-soon", "2026-12-08T09:00:00Z", "2026-12-08T12:00:00Z"),
    ]),
  ).toEqual([
    "keys-soon",
    "keys-late",
    "colleague",
    "digest",
    "agent-question",
  ]);
});

it("names a waiting card that arrived behind the pile, and only that", () => {
  const digest = card("digest", "2026-12-08T06:00:00Z");
  const colleague = card("colleague", "2026-12-08T07:00:00Z");
  const keysCard = waiting(
    "keys",
    "2026-12-08T09:00:00Z",
    "2026-12-08T12:00:00Z",
  );
  // Sorted from the start: it is on top, nothing to say.
  expect(waitingBehind(reconcile([], [digest, colleague, keysCard]))).toBe(
    undefined,
  );
  // Arrived while the person works: it joins the end, nothing moves, the line names it.
  const queue = reconcile(
    ["digest", "colleague"],
    [digest, colleague, keysCard],
  );
  expect(queue.map((c) => c.key)).toEqual(["digest", "colleague", "keys"]);
  expect(waitingBehind(queue)?.key).toBe("keys");
  // Put back by the person: not named again.
  expect(waitingBehind(queue, new Set(["keys"]))).toBe(undefined);
  // Two waiting behind: the earlier deadline is named.
  const sooner = waiting(
    "sooner",
    "2026-12-08T10:00:00Z",
    "2026-12-08T11:00:00Z",
  );
  expect(waitingBehind([...queue, sooner])?.key).toBe("sooner");
});

it("fixes the order from the first cards shown, so a live arrival joins the end", () => {
  const digest = card("digest", "2026-12-08T06:00:00Z");
  const keysCard = waiting(
    "keys",
    "2026-12-08T09:00:00Z",
    "2026-12-08T12:00:00Z",
  );
  // First render with cards: the order is fixed now, before any action.
  const first = pile(null, [digest]);
  expect(first.fixed).toEqual(["digest"]);
  // The first live update brings a key request: it joins the end, the line names it.
  const next = pile(first.fixed ?? null, [digest, keysCard]);
  expect(next.queue.map((c) => c.key)).toEqual(["digest", "keys"]);
  expect(next.fixed).toBeUndefined();
  expect(waitingBehind(next.queue)?.key).toBe("keys");
  // A focused card leads, even when it arrives after the rest.
  const focused = pile(null, [digest], "request:r1");
  expect(focused.fixed).toEqual(["request:r1", "digest"]);
});

it("names a late arrival with an earlier deadline when everything already waits", () => {
  const late = waiting("late", "2026-12-08T07:00:00Z", "2026-12-08T18:00:00Z");
  const later = waiting(
    "later",
    "2026-12-08T07:30:00Z",
    "2026-12-08T20:00:00Z",
  );
  const urgent = waiting(
    "urgent",
    "2026-12-08T09:00:00Z",
    "2026-12-08T10:00:00Z",
  );
  const queue = reconcile(["late", "later"], [late, later, urgent]);
  expect(queue.map((c) => c.key)).toEqual(["late", "later", "urgent"]);
  expect(waitingBehind(queue)?.key).toBe("urgent");
  // Not the card the person is on, not one they put back.
  expect(waitingBehind(queue, new Set(), "urgent")).toBe(undefined);
  expect(waitingBehind(queue, new Set(["urgent"]))).toBe(undefined);
  // In its place by deadline: nothing to name.
  expect(waitingBehind(reconcile(["late", "later"], [late, later]))).toBe(
    undefined,
  );
});
