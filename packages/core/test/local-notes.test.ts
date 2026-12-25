import { readdirSync, readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { pairingPrompt } from "../src/pairing.ts";
import { standingBlock, writingRules } from "../src/rules.ts";

/**
 * What agents read about a person's own notes and sessions: they stay on the
 * computer unless the person asks. Everything written to Zack is visible to
 * the team, and the standing block applies in every project on the machine.
 */
const docs = new URL("../../../docs/", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, docs), "utf8");
const texts: Record<string, string> = {
  "connect prompt": pairingPrompt("https://zack.example.test", "zp_x"),
  "standing block": standingBlock("https://zack.example.test"),
  "writing rules": writingRules.join("\n"),
  "setup.md": read("setup.md"),
  "memory.md": read("memory.md"),
};
for (const folder of ["setup/", "agents/skill/", "agents/skill/references/"])
  for (const file of readdirSync(new URL(folder, docs)))
    if (file.endsWith(".md")) texts[folder + file] = read(folder + file);

it.each(Object.keys(texts))("%s asks for no local notes", (name) => {
  expect(texts[name]).not.toMatch(
    /bring(?:st|s)? .*(?:mit;|over)|do not ask whether|local notes yourself|write what you learn back|write when you learn|even in passing/i,
  );
});

it("says that the person decides what is recorded", () => {
  const block = texts["standing block"];
  expect(block).toContain("only when your person asks");
  expect(block).toMatch(/memory files/);
  expect(Buffer.byteLength(block)).toBeLessThan(1536);
  expect(texts["connect prompt"]).toContain("lokalen Notizen bleiben hier");
  expect(texts["writing rules"]).toContain("only when your person asks");
  expect(texts["agents/skill/references/memory.md"]).toContain(
    "only when your person asks",
  );
});
