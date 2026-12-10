import { expect, it } from "vitest";
import type { InboxItem } from "../model";
import { linkedRow, rowCardKey } from "./request.card";

type Row = NonNullable<Parameters<typeof linkedRow>[2]>;
const request = (extra: Partial<Row>) =>
  ({
    id: "k1",
    state: "pending",
    createdAt: "2026-12-09T08:00:00Z",
    closedAt: null,
    stoppedAt: null,
    prompt: null,
    asksYou: true,
    question: { question: "Schlüssel für die Zahlungen freigeben?" },
    approval: { review: { batch: "b1", stage: "person", keys: ["LIVE_KEY"] } },
    ...extra,
  }) as unknown as Row;

it("draws an open key request a link points at as its own card, also past the loaded rows", () => {
  // Not among the 200 loaded rows: the card is still the one to answer.
  const row = linkedRow("k1", [], request({}));
  expect(row).toMatchObject({
    card: "request:k1",
    requestId: "k1",
    role: "blocker",
  });
  // Among them: the row the Inbox has is drawn, nothing is added.
  const loaded = { requestId: "k1", card: "request:k1" } as InboxItem;
  expect(linkedRow("k1", [loaded], request({}))).toBeUndefined();
  // Settled, or open but asking someone else (the sending owner of a
  // hand-over reads it): the read-only card, never one to answer.
  expect(
    linkedRow("k1", [], request({ state: "answered", asksYou: false })),
  ).toBeUndefined();
  expect(linkedRow("k1", [], request({ asksYou: false }))).toBeUndefined();
});

it("opens a link that does not ask the viewer read-only, and leaves its row under Notiert", () => {
  const item = { requestId: "k1", card: "request:k1" } as InboxItem;
  // A takeover past its deadline with its row not yet cleared: the link's
  // card is the read-only one (`request:k1`); the row's card is another.
  expect(rowCardKey(item, "k1", request({ asksYou: false }))).toBe(
    "noted:request:k1",
  );
  // One that asks the viewer is answered on its ordinary card.
  expect(rowCardKey(item, "k1", request({}))).toBe("request:k1");
  // Without a link, or before the request is loaded, the row's own card.
  expect(rowCardKey(item, undefined, request({ asksYou: false }))).toBe(
    "request:k1",
  );
  expect(rowCardKey(item, "k1", undefined)).toBe("request:k1");
  expect(rowCardKey(item, "k2", request({ asksYou: false }))).toBe(
    "request:k1",
  );
});
