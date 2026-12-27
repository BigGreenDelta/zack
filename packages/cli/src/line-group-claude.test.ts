import { mkdir, mkdtemp, readFile, writeFile } from "node:fs/promises";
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
  await mkdir(join(home, "config"));
  vi.stubEnv("HOME", home);
  vi.stubEnv("CLAUDE_CONFIG_DIR", join(home, "personal"));
  vi.stubEnv("CLAUDE_CODE_OAUTH_TOKEN", "");
  await mkdir(join(home, "personal"));
  await writeFile(
    join(home, "personal", ".credentials.json"),
    JSON.stringify({ claudeAiOauth: { accessToken: "invented" } }),
  );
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
  expect(flag("--permission-mode")).toBe("dontAsk");
  expect(flag("--tools")).toBe("Read,Glob,Grep,Edit,Write,WebSearch");
  expect(flag("--allowedTools")).toBe("Read(./**),Edit(./**),WebSearch");
  expect(flag("--mcp-config")).toBe('{"mcpServers":{}}');
  expect(flag("--system-prompt")).toBe(input.instruction);
  expect(JSON.stringify(args)).not.toMatch(/zack|WebFetch|question/i);
  expect(env).toMatchObject({
    CLAUDE_CONFIG_DIR: join(home, "config"),
    // A stored sign-in would bring the account's email into the turn.
    CLAUDE_SECURESTORAGE_CONFIG_DIR: join(home, "config"),
    CLAUDE_CODE_OAUTH_TOKEN: "invented-renewed",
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

it("starts nothing without a token or with an account in the group configuration", async () => {
  const run = groupClaude(program, join(home, "config"));
  await writeFile(
    join(home, "config", ".claude.json"),
    JSON.stringify({ oauthAccount: { emailAddress: "a@example.invalid" } }),
  );
  await expect(run(turn("Member: question"))).rejects.toThrow();
  await writeFile(join(home, "config", ".claude.json"), "{}");
  await writeFile(join(home, "personal", ".credentials.json"), "{}");
  await expect(run(turn("Member: question"))).rejects.toMatchObject({
    logDetail: ": exit 1: Not signed in",
  });
  await expect(readFile(join(home, "last-run.json"))).rejects.toThrow();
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

it("masks before shortening visible updates and keeps final words out of progress", async () => {
  const onStep = vi.fn(),
    onSaid = vi.fn();
  await groupClaude(
    program,
    join(home, "config"),
  )({ ...turn("group steps"), onStep, onSaid });
  expect(onStep.mock.calls).toHaveLength(2);
  expect(onStep.mock.calls[0][0]).toEqual({
    name: "",
    said: true,
    text: `${"a".repeat(107)} [redacted]`,
  });
  expect(onStep.mock.calls[1][0].name).toBe("Read");
  expect(JSON.stringify(onStep.mock.calls)).not.toMatch(
    /private|final words|abcde/,
  );
  expect(onSaid.mock.calls.map((c) => c[0])).toEqual([
    `${"a".repeat(107)} Bearer abcdefghijkl`,
    "final words",
  ]);
});

it("takes the silent word out of a step before it is shortened", async () => {
  const onStep = vi.fn();
  await groupClaude(
    program,
    join(home, "config"),
  )({ ...turn("group silence"), onStep });
  expect(onStep.mock.calls[0][0].text).toBe("a".repeat(107));
});

it.each(["webhook", "group"] as const)(
  "limits %s jobs to their tools without persistence",
  async (job) => {
    const input = {
      ...turn("group steps"),
      job,
      onStep: vi.fn(),
      onSaid: vi.fn(),
    };
    const run = groupClaude(program, join(home, "config"));
    expect(await run(input)).toBe("Message 1");
    const { args } = JSON.parse(
      await readFile(join(home, "last-run.json"), "utf8"),
    );
    expect(args).toContain("--no-session-persistence");
    expect(args).toContain("--restricted");
    expect(args[args.indexOf("--tools") + 1]).toBe(
      job === "webhook" ? "WebSearch" : "Read,Glob,Grep,Edit,Write,WebSearch",
    );
    expect(args[args.indexOf("--allowedTools") + 1]).toBe(
      job === "webhook" ? "WebSearch" : "Read(./**),Edit(./**),WebSearch",
    );
    expect(input.onStep).not.toHaveBeenCalled();
    expect(input.onSaid).not.toHaveBeenCalled();
    await expect(run({ ...turn("offer more"), job })).rejects.toMatchObject({
      sentence: "listener.moreTools",
    });
  },
);

it("writes a further message to the running program and keeps every answer", async () => {
  // Echoes each input. The first message after the result gets one of its own.
  const path = join(home, "stream.mjs");
  await writeFile(
    path,
    `#!/usr/bin/env node
import { createInterface } from "node:readline";
const say = (row) => console.log(JSON.stringify(row));
if (process.argv[2] === "auth") process.exit(0);
let n = 0;
const lines = createInterface({ input: process.stdin });
lines.on("line", (line) => {
  const row = JSON.parse(line);
  n += 1;
  if (n === 1) {
    say({ type: "system", subtype: "init", tools: [], permissionMode: "dontAsk", mcp_servers: [] });
    return say({ ...row, isReplay: true });
  }
  if (n === 2) {
    say({ ...row, isReplay: true });
    say({ type: "result", is_error: false, result: "One. " + row.message.content });
  }
  if (n === 3) {
    say({ ...row, isReplay: true });
    say({ type: "result", is_error: row.message.content === "fail", result: "Two." });
    if (row.message.content === "fail") process.exitCode = 1;
  }
});
`,
    { mode: 0o755 },
  );
  const run = groupClaude(path, join(home, "config"));
  for (const last of ["third", "fail"]) {
    const read: string[] = [];
    const onAnswered = vi.fn();
    const ended = run({
      ...turn("First: question"),
      onAnswered,
      async followUps(write, closed) {
        // Both are on their way before the first result.
        expect(write("second", () => read.push("second"))).toBe(true);
        expect(write(last, () => read.push(last))).toBe(true);
        await new Promise((resolve) =>
          closed.addEventListener("abort", resolve, { once: true }),
        );
        expect(write("fourth", () => read.push("fourth"))).toBe(false);
      },
    });
    if (last === "fail")
      await expect(ended).rejects.toMatchObject({
        sentence: "listener.claudeFailed",
      });
    else expect(await ended).toBe("One. second\n\nTwo.");
    expect(read).toEqual(["second", last]);
    expect(onAnswered).toHaveBeenLastCalledWith("One. second");
  }
});
