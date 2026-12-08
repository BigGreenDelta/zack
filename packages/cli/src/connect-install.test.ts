import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { harnesses } from "./hook-events.ts";
import { standingBlock } from "./standing-block.ts";

let home: string;
const identity = {
  url: "https://zack.example.test",
  handle: "takt",
  person: "Nela Flock",
};

beforeEach(async () => {
  home = await mkdtemp(join(process.cwd(), "node_modules/.zack-connect-test-"));
  vi.stubEnv("HOME", home);
  vi.stubEnv("USERPROFILE", home);
  vi.stubEnv("XDG_CONFIG_HOME", join(home, ".config"));
  vi.stubEnv("CODEX_HOME", join(home, ".codex"));
  vi.stubEnv("CLAUDE_CONFIG_DIR", undefined);
  vi.stubEnv("GEMINI_CLI_HOME", undefined);
  vi.stubEnv("ZACK_PROFILE", undefined);
  vi.stubEnv("PATH", ""); // Unit tests exercise formats; live Codex supplies trust hashes.
  vi.resetModules();
}, 30_000);
afterEach(async () => {
  vi.unstubAllEnvs();
  await rm(home, { recursive: true, force: true });
});

async function fixture(path: string, value: string) {
  await mkdir(dirname(join(home, path)), { recursive: true });
  await writeFile(join(home, path), value);
}
async function harnessFiles() {
  const snapshot = new Map<string, string>();
  for (const dir of [
    ".claude",
    ".codex",
    ".gemini",
    ".cursor",
    ".agents",
    ".claude.json",
  ]) {
    const visit = async (path: string): Promise<void> => {
      const entries = await readdir(join(home, path), {
        withFileTypes: true,
      }).catch(() => undefined);
      if (entries) {
        for (const entry of entries) await visit(join(path, entry.name));
        return;
      }
      const raw = await readFile(join(home, path), "utf8").catch(() => null);
      if (raw !== null) snapshot.set(path, raw);
    };
    await visit(dir);
  }
  return snapshot;
}

it("installs all five formats and restores every pre-existing file byte for byte", async () => {
  await fixture(
    ".claude/CLAUDE.md",
    `\uFEFF${"Personal instructions\r\n".repeat(150)}Last line has no newline`,
  );
  await fixture(
    ".claude/settings.json",
    '{ "hooks":{"Stop":[{"hooks":[{"type":"command","command":"old"}]}]}, "other": true }\n',
  );
  await fixture(
    ".claude.json",
    '{ "mcpServers": {"demo":{"command":"fixture","env":{"SECRET":"private-fixture-value"}}} }',
  );
  await fixture(".codex/AGENTS.md", "Global fallback");
  await fixture(".codex/AGENTS.override.md", "Override\n");
  await fixture(".codex/config.toml", '# Personal config\nmodel = "local"\n');
  await fixture(".gemini/GEMINI.md", "Shared notes\n");
  await fixture(".gemini/settings.json", "{\n}\n");
  await fixture(
    ".cursor/mcp.json",
    '{\n// Workspace preference\n"mcpServers": {},\n}\n',
  );
  await fixture(".cursor/permissions.json", '{"mcpAllowlist":["demo:search"]}');
  const before = await harnessFiles();
  const { installConnection, removeConnection } = await import(
    "./connect-install.ts"
  );
  const report = await installConnection(identity, [...harnesses]);
  expect(report.skills.every(({ state }) => state === "installed")).toBe(true);
  expect(report.mcp.every(({ state }) => state === "added")).toBe(true);
  const installed = await harnessFiles();
  expect(installed.get(".claude/CLAUDE.md")?.slice(0, 1536)).toContain(
    "Before finishing, record",
  );
  expect(installed.get(".claude/settings.json")).toContain("subagent-start");
  expect(installed.get(".codex/hooks.json")).toContain("PermissionRequest");
  expect(installed.get(".codex/AGENTS.md")).toBe("Global fallback");
  expect(installed.get(".codex/AGENTS.override.md")).toContain(
    "Zack, this team's shared brain",
  );
  expect(installed.get(".gemini/GEMINI.md")?.match(/zack:begin/g)).toHaveLength(
    1,
  );
  expect(installed.get(".gemini/config/hooks.json")).toContain("PreInvocation");
  expect(installed.get(".gemini/settings.json")).toContain("BeforeAgent");
  expect(installed.get(".cursor/rules/zack.mdc")).toMatch(
    /^---\ndescription: .*\nalwaysApply: true/,
  );
  expect(installed.get(".cursor/permissions.json")).toContain("zack:*");
  expect(
    await readFile(join(home, ".config/zack/connect-install.json"), "utf8"),
  ).not.toContain("private-fixture-value");
  await installConnection(identity, [...harnesses]);
  expect(await harnessFiles()).toEqual(installed);
  await removeConnection();
  expect(await harnessFiles()).toEqual(before);
}, 30_000);

it("keeps damaged markers and locally changed hooks while removing other installed entries", async () => {
  const { installConnection, inspectConnection, removeConnection } =
    await import("./connect-install.ts");
  await installConnection(identity, ["claude-code", "cursor"]);
  const block = "My text\n<!-- zack:begin v1 -->\nDamaged\n";
  await fixture(".claude/CLAUDE.md", block);
  const path = ".claude/settings.json";
  const config = JSON.parse(await readFile(join(home, path), "utf8"));
  config.hooks.Stop[0].hooks[0].command = "my-own-command";
  config.localPreference = true;
  await fixture(path, JSON.stringify(config));
  expect(await inspectConnection(["claude-code"])).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        name: "claude-code",
        detail: expect.stringContaining("damaged"),
      }),
    ]),
  );
  const removed = await removeConnection();
  expect(removed).toEqual(
    expect.arrayContaining([expect.stringContaining("Kept changed")]),
  );
  expect(await readFile(join(home, ".claude/CLAUDE.md"), "utf8")).toBe(block);
  expect(JSON.parse(await readFile(join(home, path), "utf8"))).toEqual({
    hooks: {
      Stop: [
        { hooks: [{ type: "command", timeout: 5, command: "my-own-command" }] },
      ],
    },
    localPreference: true,
  });
  expect((await harnessFiles()).has(".cursor/hooks.json")).toBe(false);
}, 30_000);

it("leaves room for an international identity within the standing block budget", () => {
  expect(
    Buffer.byteLength(
      standingBlock({
        url: `https://zack.example.test/${"x".repeat(300)}`,
        handle: "h".repeat(64),
        person: "界".repeat(150),
      }),
    ),
  ).toBeLessThanOrEqual(1536);
});
