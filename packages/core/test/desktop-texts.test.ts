import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";
import { parseEnvBlock } from "../src/env.ts";
import envCases from "./env-cases.json";

// The desktop app (apps/desktop, Rust) embeds these server files in its cargo
// tests and runs the same cases. Each has its test on this side too, so both
// readers of a file are checked; the desktop job runs when one changes.
const repo = new URL("../../../", import.meta.url);
const desktop = new URL("apps/desktop/src/", repo);
const listed = new Set([
  "packages/core/src/desk-figures.json", // desks.test.ts
  "packages/core/test/desks.cases.json", // desks.test.ts
  "packages/core/test/env-cases.json", // below
  "packages/core/test/view.cases.json", // view.test.ts
]);

it.each(envCases)("reads a .env as the desktop does: $name", (fixture) => {
  const parsed = parseEnvBlock(fixture.input);
  expect(parsed.entries.map((e) => [e.name, e.value])).toEqual(fixture.entries);
  expect(parsed.empty).toEqual(fixture.empty);
  expect(parsed.invalid).toEqual(fixture.invalid);
});

it("names every server file the desktop embeds", () => {
  const files: string[] = [];
  const walk = (dir: string) => {
    for (const name of readdirSync(dir)) {
      const path = join(dir, name);
      if (statSync(path).isDirectory()) walk(path);
      else if (path.endsWith(".rs")) files.push(path);
    }
  };
  walk(desktop.pathname);
  const embedded = new Set<string>();
  for (const file of files)
    for (const [, path] of readFileSync(file, "utf8").matchAll(
      /include_str!\("(?:\.\.\/)+((?:packages|apps\/web)\/[^"]+)"\)/g,
    ))
      embedded.add(path);
  expect(
    [...embedded].filter((path) => !listed.has(path)),
    "server files the desktop embeds without a test on this side",
  ).toEqual([]);
});
