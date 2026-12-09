import { describe, expect, it } from "vitest";
import { bundleSlug, isEnvBlock, normalizeName, parseEnvBlock } from "./env";

describe("parseEnvBlock", () => {
  it("reads names and values, quotes, export and comments", () => {
    const block = [
      "# speech",
      "export SPEECH_KEY=canary-one",
      'SEARCH_KEY="canary two"',
      "PLAIN=abc # trailing",
      "lower_case=x",
      "",
      "MULTI='line1",
      "line2'",
    ].join("\n");
    const { entries, invalid } = parseEnvBlock(block);
    expect(entries.map((e) => e.name)).toEqual([
      "SPEECH_KEY",
      "SEARCH_KEY",
      "PLAIN",
      "MULTI",
    ]);
    expect(entries.map((e) => e.value)).toEqual([
      "canary-one",
      "canary two",
      "abc",
      "line1\nline2",
    ]);
    expect(invalid).toEqual(["lower_case"]);
  });
  it("keeps the last of repeated names", () => {
    expect(parseEnvBlock("A=1\nA=2").entries).toEqual([
      { name: "A", value: "2" },
    ]);
  });
  it("tells a block from a single value", () => {
    expect(isEnvBlock("sk-canary-value")).toBe(false);
    expect(isEnvBlock("A=1\nB=2")).toBe(true);
    expect(isEnvBlock("SPEECH_KEY=abc")).toBe(true);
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
