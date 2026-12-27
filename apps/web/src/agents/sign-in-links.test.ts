import { translator } from "@zack/i18n";
import { expect, it } from "vitest";
import { findSettings, signInSettings } from "../settings/find-settings";
import { agentLink, currentAgentHash } from "./sign-in-links";

it("follows the built-in author's old card link even when its new handle was taken", () => {
  const handles = new Map([["zack-ki", { handle: "zack-ai-2" }]]);
  expect(currentAgentHash("agent-card-zack-ki", handles)).toBe(
    "agent-card-zack-ai-2",
  );
  expect(currentAgentHash("connection-two", handles)).toBe("connection-two");
});

it("links new, lost and chore inbox cards to the same sign-in and old cards to their agent", () => {
  const link = { to: "/agents", hash: "connection-two" };
  expect(agentLink({ connectionId: "two", agentHandle: "fern" })).toEqual(link);
  expect(agentLink({ connection: "two" })).toEqual(link);
  expect(agentLink({ agentHandle: "fern" }).hash).toBe("agent-card-fern");
});

it.each(["en", "de"] as const)(
  "finds a machine or agent by keyboard and in settings in %s",
  (language) => {
    const row = { agent: "fern-may", agentName: "Fern", verifiedHost: null };
    const settings = signInSettings(
      [
        {
          ...row,
          id: "one",
          client: "Codex on maple",
          signInName: "Evening shift",
        },
        { ...row, id: "two", client: "Codex on birch" },
      ],
      language,
      translator(language),
    );
    expect(findSettings(settings, "evening")[0].title).toBe("Evening shift");
    expect(findSettings(settings, "maple")).toHaveLength(0);
    expect(findSettings(settings, "fern-may")).toHaveLength(2);
    expect(findSettings(settings, "birch")[0]).toMatchObject({
      section: "agents",
      id: agentLink({ connectionId: "two" }).hash,
      title: language === "en" ? "Codex on birch" : "Codex auf birch",
    });
  },
);
