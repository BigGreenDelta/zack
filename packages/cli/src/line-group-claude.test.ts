import { mkdir, mkdtemp, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { groupClaude } from "./line-group-claude.ts";
import { newSession } from "./line-state.ts";

const program = fileURLToPath(
  new URL("../test/claude-standin.mjs", import.meta.url),
);
let home: string;
beforeEach(async () => {
  home = await mkdtemp(join(tmpdir(), "closed-"));
  await mkdir(join(home, "topic"));
  vi.stubEnv("HOME", home);
});
afterEach(() => vi.unstubAllEnvs());

function turn(prompt: string) {
  return {
    cwd: join(home, "topic"),
    instruction: "Group instructions",
    prompt,
    signal: AbortSignal.timeout(5000),
    session: newSession(),
    onSession: vi.fn(async () => {}),
  };
}

it("opens only the group's tools and configuration with the user's sign-in", async () => {
  vi.stubEnv("CLAUDE_CONFIG_DIR", join(home, "personal"));
  vi.stubEnv("ZACK_KEYCHAIN", "off");
  vi.stubEnv("ZACK_URL", "unwanted");
  vi.stubEnv("CLAUDE_CODE_EXTRA", "unwanted");
  const input = turn("Member: question");
  const run = groupClaude(program, join(home, "config"));
  expect(await run(input)).toBe("Message 1");
  expect(input.onSession).toHaveBeenCalledWith(input.session.id);
  const { args, env, text, cwd } = JSON.parse(
    await readFile(join(home, "last-run.json"), "utf8"),
  );
  const flag = (key: string) => args[args.indexOf(key) + 1];
  expect(args).toEqual(
    expect.arrayContaining([
      "--restricted",
      "--strict-mcp-config",
      "--disable-slash-commands",
      "--no-chrome",
    ]),
  );
  expect(flag("--settings")).toBe('{"disableAllHooks":true}');
  expect(flag("--setting-sources")).toBe("");
  expect(flag("--permission-prompts")).toBe("none");
  expect(flag("--tools")).toBe("Read,Glob,Grep,Edit,Write,WebSearch");
  expect(flag("--allowedTools")).toBe("Read(./**),Edit(./**),WebSearch");
  expect(flag("--mcp-config")).toBe('{"mcpServers":{}}');
  expect(flag("--system-prompt")).toBe(input.instruction);
  expect(JSON.stringify(args)).not.toMatch(/zack|WebFetch|question/i);
  expect(env).toMatchObject({
    CLAUDE_CONFIG_DIR: join(home, "config"),
    CLAUDE_SECURESTORAGE_CONFIG_DIR: join(home, "personal"),
    CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS: "1",
    CLAUDE_CODE_DISABLE_ATTACHMENTS: "1",
    CLAUDE_CODE_DISABLE_CLAUDE_MDS: "1",
    ENABLE_CLAUDEAI_MCP_SERVERS: "false",
  });
  expect(
    Object.keys(env).filter(
      (key) => key.startsWith("ZACK_") || key === "CLAUDE_CODE_EXTRA",
    ),
  ).toEqual([]);
  expect({ text, cwd }).toEqual({ text: input.prompt, cwd: input.cwd });
  input.session.started = true;
  expect(await run(input)).toBe("Message 2");
});

it.each(["offer more", "extra server", "skip init"])(
  "rejects unsafe startup: %s",
  async (prompt) => {
    const input = turn(prompt);
    await expect(
      groupClaude(program, join(home, "config"))(input),
    ).rejects.toMatchObject({
      sentence:
        prompt === "skip init" ? "listener.claudeFailed" : "listener.moreTools",
    });
    expect(input.onSession).not.toHaveBeenCalled();
  },
);
