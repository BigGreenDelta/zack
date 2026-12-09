import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { parseEnvBlock } from "../src/env.ts";
import { pairingMinutes, pairingPrompt } from "../src/pairing.ts";

// The desktop app (apps/desktop, Rust) keeps its own copies of a few server
// texts, for when the server sends none. Its cargo tests compare them byte for
// byte, but CI runs no cargo tests: this test runs those comparisons in the
// normal test run, so changing a text here without the desktop fails here.

const repo = new URL("../../../", import.meta.url);
const desktop = new URL("apps/desktop/src/", repo);
const read = (path: string) => readFileSync(new URL(path, repo), "utf8");

/** The body of the first Rust `format!("…")` after `anchor`, unescaped. */
function rustFormat(source: string, anchor: string): string {
  const at = source.indexOf(anchor);
  expect(at, `${anchor} in the desktop source`).toBeGreaterThanOrEqual(0);
  const start = source.indexOf("format!(\n", at);
  const open = source.indexOf('"', start);
  let end = open + 1;
  while (source[end] !== '"' || source[end - 1] === "\\") end += 1;
  return source
    .slice(open + 1, end)
    .replace(/\\(n|t|"|\\)/g, (_, c: string) =>
      c === "n" ? "\n" : c === "t" ? "\t" : c,
    );
}

/** Fills `{name}` placeholders; `{{` and `}}` are literal braces in Rust. */
function fill(template: string, values: Record<string, string>): string {
  return template.replace(
    /\{\{|\}\}|\{([A-Za-z_][A-Za-z0-9_]*)\}/g,
    (match, name) => {
      if (match === "{{") return "{";
      if (match === "}}") return "}";
      expect(Object.keys(values), `placeholder {${name}}`).toContain(name);
      return values[name];
    },
  );
}

/** A `pub const NAME: type = value;` from Rust source. */
function rustConst(source: string, name: string): string {
  const match = new RegExp(`pub const ${name}: [^=]+= ([^;]+);`).exec(source);
  expect(match, name).not.toBeNull();
  return (match as RegExpExecArray)[1].trim();
}

/**
 * Every server text the desktop copies: the server source it follows and a
 * comparison of the two. A new copy guarded by a cargo test belongs here.
 */
const copies = [
  {
    name: "the connect prompt (pairingPrompt)",
    server: "packages/core/src/pairing.ts",
    check() {
      const rust = read("apps/desktop/src/api/agents.rs");
      expect(Number(rustConst(rust, "PAIRING_MINUTES"))).toBe(pairingMinutes);
      // Placeholder for placeholder: each one becomes a marker on both sides.
      const desk = fill(rustFormat(rust, "pub fn pairing_prompt("), {
        origin: "<ORIGIN>",
        code: "<CODE>",
        PAIRING_MINUTES: String(pairingMinutes),
      });
      expect(desk).toBe(pairingPrompt("<ORIGIN>", "<CODE>"));
    },
  },
  {
    name: "the shared .env cases (parseEnvBlock)",
    server: "packages/core/test/env-cases.json",
    check() {
      const cases = JSON.parse(read("packages/core/test/env-cases.json")) as {
        name: string;
        input: string;
        entries: [string, string][];
        empty: string[];
        invalid: string[];
      }[];
      expect(cases.length).toBeGreaterThan(0);
      for (const fixture of cases) {
        const parsed = parseEnvBlock(fixture.input);
        expect(
          parsed.entries.map((e) => [e.name, e.value]),
          fixture.name,
        ).toEqual(fixture.entries);
        expect(parsed.empty, fixture.name).toEqual(fixture.empty);
        expect(parsed.invalid, fixture.name).toEqual(fixture.invalid);
      }
    },
  },
];

describe("the desktop's copies of server texts", () => {
  for (const copy of copies)
    it(`match the server: ${copy.name}`, () => copy.check());

  it("are all listed here", () => {
    // A desktop file that embeds a server source compares a copy against it;
    // that comparison has to run here too.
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
    const listed = new Set(copies.map((copy) => copy.server));
    expect(
      [...embedded].filter((path) => !listed.has(path)),
      "server sources the desktop embeds but this test does not compare",
    ).toEqual([]);
    expect(embedded.size).toBeGreaterThan(0);
  });
});
