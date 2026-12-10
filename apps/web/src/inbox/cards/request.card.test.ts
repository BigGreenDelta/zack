import { expect, it } from "vitest";
import type { InboxItem } from "../model";
import { linkedRow } from "./request.card";

type Row = NonNullable<Parameters<typeof linkedRow>[2]>;
const request = (extra: Partial<Row>) =>
  ({
    id: "k1",
    state: "pending",
    createdAt: "2026-12-09T08:00:00Z",
    closedAt: null,
    stoppedAt: null,
    prompt: null,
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
  // Settled: the settled card says how it ended.
  expect(linkedRow("k1", [], request({ state: "answered" }))).toBeUndefined();
});
