import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  utimes,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, win32 } from "node:path";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { logRoots } from "./save-log.ts";

vi.mock("./embedded.ts", () => ({ embeddedVersion: "test" }));

const session = "11111111-2222-3333-4444-555555555555";
const id = "22222222-3333-4444-5555-666666666666";
const origin = "https://zack.example";
const url = `/wiki/saved/${id}`;
const user = (n: number, content: unknown, extra = {}) => ({
  type: "user",
  uuid: String(n),
  timestamp: `2026-01-01T01:00:${String(n).padStart(2, "0")}Z`,
  message: { content },
  ...extra,
});
const assistant = (n: number, ...content: unknown[]) => ({
  ...user(n, content),
  type: "assistant",
});
const say = (text: string) => ({ type: "text", text });
const call = {
  type: "tool_use",
  input: { command: "zack save --from-command" },
};
const chat = [
  user(1, "Plan <system-reminder>hidden</system-reminder>"),
  assistant(2, { type: "thinking", text: "hidden" }, say("Check"), {
    type: "tool_use",
    input: "hidden",
  }),
  user(3, [{ type: "tool_result", content: "hidden" }]),
  user(4, "hidden", { isCompactSummary: true }),
  user(5, "hidden", { isSidechain: true }),
  {
    type: "attachment",
    uuid: "6",
    attachment: {
      type: "queued_command",
      commandMode: "prompt",
      prompt: [say("while waiting")],
    },
  },
  user(7, [], { toolUseResult: { answers: { "Which?": "Blue" } } }),
  assistant(8, say("Done, password: /a,b;42"), say("Also done.\u0000\ud800")),
  user(9, "/save"),
  assistant(10, say("Saving."), call),
];

let home: string, log: string, state: string;
let save: typeof import("./save.ts").saveChat;
const post = vi.fn(async (_addr: string, _init: RequestInit) =>
  Response.json({ ok: true, data: { id, url } }),
);
const sent = (n = 0) => JSON.parse(String(post.mock.calls[n][1].body));
const empty = async () => "";
async function write(rows: unknown[], path = log) {
  await mkdir(dirname(path), { recursive: true });
  await writeFile(
    path,
    `${rows.map((r) => JSON.stringify(r)).join("\r\n")}\r\n{broken`,
  );
}

beforeEach(async () => {
  home = await mkdtemp(join(tmpdir(), "save logs "));
  for (const key of [
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "CODEX_THREAD_ID",
    "FAST_SAVE_STATE_DIR",
    "FAST_SAVE_ZACK_PROJECT",
    "FAST_SAVE_ZACK_PROFILE",
    "ZACK_PROFILE",
    "ZACK_TOKEN_FILE",
  ])
    vi.stubEnv(key, undefined);
  vi.stubEnv("HOME", home);
  vi.stubEnv("USERPROFILE", home);
  vi.stubEnv("XDG_CONFIG_HOME", join(home, "config"));
  vi.stubEnv("AGENT_SKILLS_ENV", join(home, "settings"));
  vi.stubEnv("XDG_STATE_HOME", home);
  vi.stubEnv("CLAUDE_CODE_SESSION_ID", session);
  vi.stubEnv("ZACK_URL", origin);
  vi.stubEnv("ZACK_TOKEN", "invented");
  vi.stubGlobal("fetch", post);
  log = join(home, ".claude", "projects", "D--demo", `${session}.jsonl`);
  state = join(home, "fast-save", `${session}.json`);
  vi.resetModules();
  save = (await import("./save.ts")).saveChat;
  await write(chat);
});
afterEach(async () => {
  vi.restoreAllMocks();
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  post.mockClear();
  await rm(home, { recursive: true, force: true });
});

it("sends just speech, queues filing and remembers only ids and time", async () => {
  expect((await save([], empty)).text).toBe(`Saved: ${origin}${url}`);
  expect(post).toHaveBeenCalledTimes(1);
  expect(post.mock.calls[0][0]).toBe(`${origin}/api/v1/op/source.ingest`);
  const input = sent();
  expect(input).toMatchObject({
    kind: "transcript",
    extract: "agent",
    urgent: false,
    meta: { origin: "fast-save", part: 1, session },
  });
  expect(input.text).toContain("Which?\nAnswer: Blue");
  expect(input.text).toContain("while waiting");
  expect(input.text).toContain("Also done.\ufffd");
  expect(input.text).not.toMatch(/hidden|\/save|\/a,b;42|Saving\./);
  expect(input.text).not.toContain("\u0000");
  expect(JSON.parse(await readFile(state, "utf8"))).toEqual({
    sources: [id],
    last_id: "10",
    last_time: user(10, "").timestamp,
  });
  expect(await readdir(dirname(state))).toEqual([`${session}.json`]);
  expect((await save([], empty)).text).toContain("Saved already");
  expect(post).toHaveBeenCalledTimes(1);
});

it("reads the old state directory and cursor, including after compaction", async () => {
  await writeFile(
    join(home, "settings"),
    "export FAST_SAVE_STATE_DIR='$HOME/old state'\nFAST_SAVE_ZACK_PROJECT=inbox\nFAST_SAVE_ZACK_PROFILE=demo\n",
  );
  const old = join(home, "old state");
  await mkdir(old);
  await writeFile(
    join(old, `${session}.json`),
    JSON.stringify({
      sources: [id, session],
      last_id: "gone",
      last_time: user(7, "").timestamp,
    }),
  );
  await save([], empty);
  expect(process.env.ZACK_PROFILE).toBe("demo");
  expect(sent()).toMatchObject({ project: "inbox", meta: { part: 3 } });
  expect(sent().text).toContain(`${id}, ${session}`);
  expect(sent().text).toContain("Also done.");
  expect(sent().text).not.toContain("while waiting");
});

it("leaves out confirmations but keeps later speech even after a notification", async () => {
  await save([], empty);
  await write([
    ...chat,
    assistant(11, say(`**Saved:** ${origin}${url}`)),
    user(12, "/save"),
    assistant(13, call),
  ]);
  expect((await save([], empty)).text).toContain("Saved already");
  await write([
    ...chat,
    assistant(11, say(`[Saved](${origin}${url})\n\nMore work`)),
    user(12, "hidden", { origin: { kind: "task-notification" } }),
    assistant(13, say("Background result")),
  ]);
  await save([], empty);
  expect(sent(1).meta.part).toBe(2);
  expect(sent(1).text).toContain("More work");
  expect(sent(1).text).toContain("Background result");
  expect(sent(1).text).not.toMatch(/Saved|hidden|Which/);
});

it("reads Windows paths and custom roots without relying on a shell", () => {
  const root = String.raw`D:\Test Folder`;
  expect(logRoots(root, win32)).toEqual({
    claude: `${root}\\.claude\\projects`,
    codex: `${root}\\.codex\\sessions`,
  });
  vi.stubEnv("CLAUDE_CONFIG_DIR", `${root}\\cc`);
  vi.stubEnv("CODEX_HOME", `${root}\\cx`);
  expect(logRoots(root, win32)).toEqual({
    claude: `${root}\\cc\\projects`,
    codex: `${root}\\cx\\sessions`,
  });
});

it("reads the note straight from a Claude command, even with shell metacharacters", async () => {
  const note = "ASAP: $HOME $(echo no) ' \" | ;\nsecond line";
  await write([
    user(1, "Start", { cwd: String.raw`D:\Work Folder\demo` }),
    user(
      2,
      `<command-name>/save</command-name>\n<command-args>${note}</command-args>`,
    ),
    assistant(3, call),
  ]);
  const stdin = vi.fn(empty);
  await save(["--from-command"], stdin);
  expect(stdin).not.toHaveBeenCalled();
  expect(sent()).toMatchObject({ urgent: true, meta: { note } });
  expect(sent().text).toContain("folder demo");
  expect(sent().text).not.toContain("<command-");
});

function rollout(thread: string) {
  return join(
    home,
    "Codex logs",
    "sessions",
    "2026",
    "01",
    "02",
    `rollout-2026-01-02T10-00-00-${thread}.jsonl`,
  );
}

const codexQuestion = {
  type: "response_item",
  payload: { type: "message", role: "user", content: "Codex question" },
};

it("requires a session for nested agents even with a missing or older log", async () => {
  vi.stubEnv("CODEX_HOME", join(home, "Codex logs"));
  vi.stubEnv("CODEX_THREAD_ID", id);
  await expect(save([], empty)).rejects.toThrow(/^NOT SAVED: .*--session <id>/);
  await write([codexQuestion], rollout(id));
  await utimes(rollout(id), 1, 1);
  await expect(save([], empty)).rejects.toThrow(/^NOT SAVED: .*--session <id>/);
  await utimes(log, 0, 0);
  await expect(save([], empty)).rejects.toThrow(/^NOT SAVED: .*--session <id>/);
  await expect(save(["--session", "missing"], empty)).rejects.toThrow(
    /^NOT SAVED:/,
  );
  expect(post).not.toHaveBeenCalled();
  await save(["--session", id], empty);
  expect(sent().text).toContain("Codex question");
  await save(["--session", session], empty);
  expect(sent(1).text).toContain("Claude Code");
});

it("never substitutes another program's log with the same id", async () => {
  vi.stubEnv("CODEX_HOME", join(home, "Codex logs"));
  vi.stubEnv("CLAUDE_CODE_SESSION_ID", undefined);
  vi.stubEnv("CODEX_THREAD_ID", session);
  await expect(save([], empty)).rejects.toThrow(/^NOT SAVED:/);
  await write([codexQuestion], rollout(id));
  vi.stubEnv("CODEX_THREAD_ID", undefined);
  vi.stubEnv("CLAUDE_CODE_SESSION_ID", id);
  await expect(save([], empty)).rejects.toThrow(/^NOT SAVED:/);
  await write([codexQuestion], rollout(session));
  await expect(save(["--session", session], empty)).rejects.toThrow(
    /^NOT SAVED: Multiple/,
  );
  expect(post).not.toHaveBeenCalled();
});

it("uses a single cursor for a Codex suffix and its full id", async () => {
  vi.stubEnv("CODEX_HOME", join(home, "Codex logs"));
  await write([codexQuestion], rollout(id));
  const suffix = id.slice(-12);
  await save(["--session", suffix], empty);
  expect(sent().meta.session).toBe(id);
  expect(await readdir(dirname(state))).toEqual([`${id}.json`]);
  expect((await save(["--session", id], empty)).text).toContain(
    "Saved already",
  );
  await write([codexQuestion], rollout(`aaaaaaaa${id.slice(8)}`));
  await expect(save(["--session", suffix], empty)).rejects.toThrow(
    /^NOT SAVED: Multiple/,
  );
  expect(post).toHaveBeenCalledTimes(1);
});

it("finds the Codex rollout and continues from line ids used by the script", async () => {
  const file = rollout(id);
  vi.stubEnv("CODEX_HOME", join(home, "Codex logs"));
  vi.stubEnv("CODEX_THREAD_ID", id);
  vi.stubEnv("CLAUDE_CODE_SESSION_ID", undefined);
  const item = (role: string, text: string) => ({
    type: "response_item",
    payload: {
      type: "message",
      role,
      content: [
        { type: role === "assistant" ? "output_text" : "input_text", text },
      ],
    },
  });
  const rows = [
    {
      type: "session_meta",
      payload: { cwd: String.raw`C:\Workspace\Codex demo` },
    },
    item("developer", "hidden"),
    item("user", "# AGENTS.md instructions\nhidden"),
    item("user", "Question"),
    item("assistant", "Reply"),
    item("user", "[$save](/skills/save/SKILL.md) срочно keep this"),
    {
      type: "response_item",
      payload: { type: "function_call", arguments: "zack save --from-command" },
    },
    {
      type: "response_item",
      payload: { type: "function_call_output", output: "NOT SAVED: hidden" },
    },
    item("assistant", "NOT SAVED: hidden"),
    item("assistant", "More"),
  ];
  await write(rows, file);
  await save(["--from-command"], empty);
  expect(sent().meta).toMatchObject({
    session: id,
    urgent: true,
    note: "срочно keep this",
  });
  expect(sent().text).toContain("Codex demo");
  expect(sent().text).toContain("Reply");
  expect(sent().text).not.toMatch(/hidden|\$save|NOT SAVED/);
  expect(
    JSON.parse(await readFile(join(dirname(state), `${id}.json`), "utf8"))
      .last_id,
  ).toBe("line-9");
  await write([...rows, item("user", "Follow up")], file);
  await save([], empty);
  expect(sent(1).text).toContain("Follow up");
  expect(sent(1).text).not.toContain("Reply");
});

it("accepts UTF-8 stdin with CRLF and strips secrets from metadata and titles", async () => {
  await write([
    user(1, "token: 1234abcd5678"),
    { type: "custom-title", customTitle: "@11:02 tab" },
  ]);
  await save([], async () => "\ufeffQuickly!\r\npassword: $a|b;42\r\n");
  expect(sent().meta).toMatchObject({
    urgent: true,
    note: "Quickly!\npassword: [secret removed]",
  });
  expect(JSON.stringify(sent())).not.toMatch(/1234abcd5678|\$a\|b;42|tab/);
  await save(["another", "note"], empty);
  expect(sent(1).meta).toMatchObject({
    note: "another note",
    part: 2,
    urgent: false,
  });
  expect(sent(1).text).toContain("no new messages");
});

it("builds a dry run for an explicit session with no writes, calls or transcript output", async () => {
  vi.stubEnv("CLAUDE_CODE_SESSION_ID", "another");
  const result = await save(
    ["--dry-run", "--urgent", "--session", session],
    empty,
  );
  expect(result.data).toMatchObject({ urgent: true, messages: 6 });
  expect(result.text).not.toMatch(/Which|Blue/);
  expect(post).not.toHaveBeenCalled();
  await expect(readdir(dirname(state))).rejects.toMatchObject({
    code: "ENOENT",
  });
});

it("fails clearly for missing and invalid session ids", async () => {
  vi.stubEnv("CLAUDE_CODE_SESSION_ID", undefined);
  for (const args of [[], ["--session", "unknown"], ["--session", "../bad"]])
    await expect(save(args, empty)).rejects.toThrow(/^NOT SAVED:/);
  expect(post).not.toHaveBeenCalled();
});

it("never reports success or moves the cursor after a refusal or malformed response", async () => {
  post
    .mockResolvedValueOnce(
      Response.json({
        ok: false,
        error: { code: "validation", message: "Too big, password: bad!22" },
      }),
    )
    .mockResolvedValueOnce(Response.json({ ok: true, data: "bad" }));
  await expect(save([], empty)).rejects.toThrow(
    "NOT SAVED: Too big, password: [secret removed]",
  );
  await expect(save([], empty)).rejects.toThrow(/^NOT SAVED:/);
  expect(await readdir(dirname(state))).toEqual([]);
  await save([], empty);
  expect(sent(2).idempotencyKey).toBe(sent().idempotencyKey);
  expect(sent(2).text).toContain("Which?");
});

it("reuses the idempotency key on a lost response and avoids the manifest cache", async () => {
  post.mockRejectedValueOnce(new Error("offline"));
  await save([], empty);
  expect(post).toHaveBeenCalledTimes(2);
  expect(sent(1)).toEqual(sent());
  expect(
    new Headers(post.mock.calls[1][1].headers).get("idempotency-key"),
  ).toBe(sent().idempotencyKey);
});

it("serializes overlapping saves of the same log", async () => {
  await Promise.all([save([], empty), save([], empty)]);
  expect(post).toHaveBeenCalledTimes(1);
});

it("reads messages added before the waiting save acquired its lock", async () => {
  const fs = await import("./home-fs.ts");
  const create = fs.mkdir;
  vi.spyOn(fs, "mkdir").mockImplementation(async (path, options) => {
    if (path === `${state}.lock`)
      await write([...chat, user(11, "Added while waiting")]);
    return create(path, options);
  });
  await save(["note"], empty);
  expect(sent().text).toContain("Added while waiting");
  expect(JSON.parse(await readFile(state, "utf8")).last_id).toBe("11");
});

it("retries a Windows lock directory pending removal without bypassing the cursor", async () => {
  const fs = await import("./home-fs.ts");
  const create = fs.mkdir;
  let attempts = 0;
  vi.stubGlobal(
    "process",
    Object.create(process, { platform: { value: "win32" } }),
  );
  vi.spyOn(fs, "mkdir").mockImplementation(async (path, options) => {
    if (path === `${state}.lock` && attempts++ === 0)
      throw Object.assign(new Error("pending removal"), { code: "EPERM" });
    return create(path, options);
  });
  await save([], empty);
  expect(attempts).toBe(2);
  expect(JSON.parse(await readFile(state, "utf8")).last_id).toBe("10");
  expect(post).toHaveBeenCalledTimes(1);
});

it("reports an accepted save even if it could not remember it", async () => {
  await mkdir(state, { recursive: true });
  expect((await save([], empty)).text).toContain("\nNot remembered:");
  expect(post).toHaveBeenCalledTimes(1);
});

it("works with a read-only config while signed in and explains expiry before sending", async () => {
  vi.stubEnv("ZACK_TOKEN", undefined);
  const client = await import("./client.ts");
  const keychain = await import("./keychain.ts");
  const fs = await import("./home-fs.ts");
  await client.writeProfile({
    url: origin,
    oauth: { clientId: "demo", store: "keychain" },
  });
  let expiresAt = Date.now() + 30_000;
  vi.spyOn(keychain, "keychainGet").mockImplementation(async () =>
    JSON.stringify({
      clientId: "demo",
      url: origin,
      accessToken: "invented",
      expiresAt,
    }),
  );
  const create = fs.mkdir;
  vi.spyOn(fs, "mkdir").mockImplementation(async (path, options) => {
    if (String(path).startsWith(client.directory))
      throw Object.assign(new Error("read only"), { code: "EROFS" });
    return create(path, options);
  });
  await save([], empty);
  expiresAt = Date.now() - 1;
  await expect(save(["again"], empty)).rejects.toThrow(
    /NOT SAVED: Sign-in expired.*read-only/,
  );
  expect(post).toHaveBeenCalledTimes(1);
});

it("keeps long speech uncut and orders the next part after it", async () => {
  const long = "Long line. ".repeat(65_000);
  await write([user(1, long)]);
  await save([], empty);
  expect(sent().text).toContain(long.trim());
  expect(sent().text.length).toBeLessThan(long.length + 1500);
  expect(sent().title.length).toBeLessThanOrEqual(100);
  await write([user(1, long), assistant(2, say("Second part"))]);
  await save([], empty);
  expect(sent(1).text).toContain("Second part");
  expect(sent(1).text).toContain(id);
  expect(sent(1).text.length).toBeLessThan(1500);
  expect(sent(1).meta.part).toBe(2);
});

it("keeps a failed command note and later work while stripping injected mail", async () => {
  await write([
    user(1, "[Orca: items [a].]\n<<<\ncontext\n>>>\n\nMy own question"),
    user(2, "/save important detail"),
    assistant(3, call),
    user(
      4,
      "──── From: agent\nmail body\n────────────────────\n\n[Agent mail. End.]\n\nMy own reply",
    ),
    user(5, "/save"),
  ]);
  await save(["--from-command"], empty);
  expect(sent().text).toContain("important detail");
  expect(sent().text).toContain("My own question");
  expect(sent().text).toContain("My own reply");
  expect(sent().text).not.toMatch(/mail body|context|Agent mail/);
});

it.each([
  ["mcp__zack__save", "asap keep the whole note", true],
  ["mcp__my-server__save", "срочно keep this too", true],
  ["mcp__my_server__save", "ordinary note\nsecond line", false],
  ["mcp__zack__save-asap", "file this first", true],
] as const)(
  "reads Claude Code command arguments for /%s",
  async (name, note, urgent) => {
    await write([
      user(1, "Subject"),
      user(
        2,
        `<command-message>${name}</command-message>
<command-name>/${name}</command-name>
<command-args>${note}</command-args>`,
      ),
      user(
        3,
        `Zack chat save request.\nInstructions\n/save ${note.split(" ")[0]}`,
        { isMeta: true },
      ),
      assistant(4, call),
    ]);
    const args = name.endsWith("-asap") ? ["--urgent"] : [];
    await save([...args, "--from-command"], empty);
    expect(sent().meta).toMatchObject({ urgent, note });
    expect(sent().text).toContain(`Note from the user: ${note}`);
    expect(sent().text).not.toMatch(/mcp__|Instructions|<command-/);
  },
);

it("uses the MCP note without copying the prompt into the transcript", async () => {
  await write([
    user(1, "Subject"),
    user(2, "Zack chat save request.\nInstructions\n/save-asap keep this"),
  ]);
  await save(["--urgent", "--from-command"], empty);
  expect(sent().meta).toMatchObject({ urgent: true, note: "keep this" });
  expect(sent().text).not.toContain("Instructions");
});

it("stops on its own deadline and reports an unconfirmed save", async () => {
  const timer = vi
    .spyOn(AbortSignal, "timeout")
    .mockReturnValueOnce(AbortSignal.abort());
  await expect(save([], empty)).rejects.toThrow(
    /NOT SAVED: No confirmation within 90 seconds/,
  );
  expect(timer).toHaveBeenCalledWith(90_000);
  expect(post).not.toHaveBeenCalled();
});

it("passes the deadline to an open stdin and stops before locking", async () => {
  const controller = new AbortController();
  vi.spyOn(AbortSignal, "timeout").mockReturnValueOnce(controller.signal);
  const read = async (signal: AbortSignal) => {
    expect(signal).toBe(controller.signal);
    controller.abort();
    signal.throwIfAborted();
    return "partial note";
  };
  await expect(save([], read)).rejects.toThrow(/^NOT SAVED: No confirmation/);
  expect(post).not.toHaveBeenCalled();
  await expect(readdir(dirname(state))).rejects.toMatchObject({
    code: "ENOENT",
  });
});
