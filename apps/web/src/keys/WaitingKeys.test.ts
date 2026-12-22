import type { OpOutput } from "@zack/core";
import { expect, it } from "vitest";
import { waitingKeys } from "./WaitingKeys";

it("includes older key decisions even after a page of unrelated or read-only requests", async () => {
  type Row = OpOutput<"request.list">["requests"][number];
  const pending = {
    id: "key",
    approval: { review: { card: {} } },
    ownerId: "me",
    state: "pending",
    asksYou: true,
  } as Row;
  const pages: (string | undefined)[] = [];
  const data = await waitingKeys("me", async (_, input) => {
    pages.push(input.before);
    return input.before
      ? { before: null, requests: [pending] }
      : {
          before: "next",
          requests: [
            { ...pending, id: "not-mine", ownerId: "other" },
            { ...pending, id: "read-only", asksYou: false },
            { ...pending, id: "answered", state: "answered" as const },
            { ...pending, id: "question", approval: null },
          ],
        };
  });
  expect(pages).toEqual([undefined, "next"]);
  expect(data.map((row) => row.id)).toEqual(["key"]);
});
