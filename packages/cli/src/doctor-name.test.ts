import { expect, it } from "vitest";
import { wakeLines } from "./doctor.ts";

it("uses the saved sign-in name verbatim in doctor and session output", () => {
  const lines = wakeLines({
    listenerMode: null,
    sessions: [],
    connections: [
      {
        id: "one",
        client: "Codex on maple",
        signInName: "Codex auf oak",
        wakeStatus: "active",
      },
    ],
  });
  expect(lines[0]).toMatch(/^Codex auf oak: /);
  expect(lines[0]).not.toContain("maple");
});
