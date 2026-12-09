import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { bundleSlug, isEnvBlock, normalizeName, parseEnvBlock } from "./env";

type EnvCase = {
  name: string;
  input: string;
  entries: [string, string][];
  empty: string[];
  invalid: string[];
};

const sharedCases: EnvCase[] = JSON.parse(
  readFileSync(
    new URL("../../../../packages/core/test/env-cases.json", import.meta.url),
    "utf8",
  ),
);

describe("parseEnvBlock", () => {
  for (const fixture of sharedCases) {
    it(fixture.name, () => {
      const parsed = parseEnvBlock(fixture.input);
      expect(parsed.entries.map((e) => [e.name, e.value])).toEqual(
        fixture.entries,
      );
      expect(parsed.empty).toEqual(fixture.empty);
      expect(parsed.invalid).toEqual(fixture.invalid);
    });
  }

  it("tells a block from a single value", () => {
    expect(isEnvBlock("sk-canary-value")).toBe(false);
    expect(isEnvBlock("A=1\nB=2")).toBe(true);
    expect(isEnvBlock("SPEECH_KEY=abc")).toBe(true);
    expect(isEnvBlock("STRIPE_KEY=   # add before launch")).toBe(true);
    expect(isEnvBlock("abc=def==")).toBe(false);
  });

  it("normalizes typed names and bundle names", () => {
    expect(normalizeName(" speech api-key ")).toBe("SPEECH_API_KEY");
    expect(bundleSlug("Staging Server Ü")).toBe("staging-server-ue");
  });

  it("keeps a collection's name as long as the server's slug", () => {
    const slug = bundleSlug("Übergabe ".repeat(12));
    expect(slug).toHaveLength(80);
    expect(slug).toMatch(/^[a-z0-9][a-z0-9-]{0,79}$/);
  });
});
