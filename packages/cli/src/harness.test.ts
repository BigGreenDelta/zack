import { expect, it } from "vitest";
import { parseHarnesses } from "./harness.ts";

it("describes a custom stdin harness with an explicit session ID and fixed arguments", () => {
  const parsed = parseHarnesses({
    fixture: {
      command: "node",
      start: ["fixture.mjs", "start", "{run}", "{options}"],
      resume: ["fixture.mjs", "resume", "{session}"],
      modelFlag: "--model",
    },
  });
  expect(Object.keys(parsed)).toEqual([
    "claude",
    "codex",
    "gemini",
    "t3",
    "fixture",
  ]);
  expect(parsed.fixture.resume).toContain("{session}");
});

it.each([
  { command: "", start: [] },
  { command: "node", start: ["{prompt}"] },
  { command: "node", start: ["{session}"] },
  { command: "node", start: [], resume: ["{cwd}"] },
  { command: "node", start: [], modelFlag: "--bad option" },
  { command: "node", start: [], shell: true },
])("rejects ambiguous or shell-driven description %j", (fixture) => {
  expect(() => parseHarnesses({ fixture })).toThrow("Invalid harness");
});
