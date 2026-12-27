#!/usr/bin/env node
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { readPrompt } from "./line-input.mjs";

const args = process.argv.slice(2);
if (args.includes("--help")) {
  console.log(
    "--restricted --strict-mcp-config --setting-sources --permission-prompts --tools --safe-mode",
  );
  process.exit(0);
}
const flag = (name) => args[args.indexOf(name) + 1];
const say = (row) => console.log(JSON.stringify(row));
if (args.join(" ") === "debug models --bundled") {
  const entry = (slug, visibility, efforts) => ({
    slug,
    display_name: slug.toUpperCase(),
    visibility,
    supported_reasoning_levels: efforts.map((effort) => ({ effort })),
  });
  say({
    models: [
      entry("tiny", "list", ["low", "high"]),
      entry("large", "list", ["medium", "high"]),
      entry("secret", "hide", ["medium"]),
      entry("--flag", "list", ["low"]),
    ],
  });
  process.exit(0);
}
const codex = args[0] === "exec";
const resumed = args.includes(codex ? "resume" : "--resume");
const resume = flag("--resume");
const session = codex
  ? resumed
    ? args.at(-2)
    : crypto.randomUUID()
  : resumed
    ? basename(resume, ".jsonl")
    : flag("--session-id");

const message = join(process.env.HOME, process.env.ZACK_LINE_MESSAGE);
const own = codex
  ? !args.includes("--ignore-user-config")
  : flag("--setting-sources") === "user,project,local";
const init = {
  type: "system",
  subtype: "init",
  model: "claude-sample",
  tools: own
    ? ["Bash", "Skill", "mcp__hidden__sample"]
    : flag("--tools").split(","),
  permissionMode: args.includes("--permission-mode")
    ? flag("--permission-mode")
    : "plan",
};
const pending = [];
const permissions = new Map();
const prompt = await readPrompt(args, (row) => {
  if (row.type === "control_response") {
    permissions.get(row.response.request_id)?.(row.response.response);
    return;
  }
  const text = row.message.content;
  appendFileSync(`${message}.added`, `${JSON.stringify(text)}\n`);
  say({ type: "command_lifecycle", state: "queued", command_uuid: row.uuid });
  if (text === "No replay") {
    say({ ...row, isReplay: false });
    say({ ...row, isReplay: true, uuid: crypto.randomUUID() });
    return;
  }
  if (prompt.includes("Drain after result")) {
    pending.push(row);
    return;
  }
  say({ ...row, isReplay: true });
  if (text === "Repeat replay") say({ ...row, isReplay: true });
  if (text.includes("private caption"))
    say({
      type: "assistant",
      message: {
        content: [
          { type: "text", text: "private bytes" },
          {
            type: "tool_use",
            name: "Read",
            input: { file_path: "private.pdf" },
          },
        ],
      },
    });
});
const turn = prompt.match(/(turn-[0-9a-f-]+)\/send\.json/)?.[1];
const parent = process.ppid;
appendFileSync(
  message,
  `${JSON.stringify({
    session,
    own,
    permissionMode: init.permissionMode,
    model: args.includes("--model") ? flag("--model") : undefined,
    effort: args.includes("--effort") ? flag("--effort") : undefined,
    safe: args.includes("--safe-mode"),
    disabled: args.includes("--disable-slash-commands"),
    streaming: args.includes("--input-format"),
    host: args.includes("--permission-prompt-tool"),
    prompt,
    resumed,
    turn,
    cwd: process.cwd(),
    restricted:
      args.includes("--restricted") &&
      flag("--setting-sources") === "" &&
      JSON.parse(flag("--settings")).disableAllHooks &&
      args.includes("--strict-mcp-config") &&
      process.env.CLAUDE_CODE_DISABLE_CLAUDE_MDS === "1",
    interrupted: prompt.includes("was cut off"),
  })}\n`,
);
if (codex && !resumed) {
  const date = new Date();
  const dir = join(
    process.env.HOME,
    ".codex",
    "sessions",
    String(date.getFullYear()),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  );
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(dir, `rollout-example-${session}.jsonl`),
    [
      { type: "session_meta", payload: { id: session, cwd: process.cwd() } },
      { type: "event_msg", payload: { type: "user_message", message: "Next" } },
    ]
      .map((row) => JSON.stringify(row))
      .join("\n"),
  );
}
if (!codex && existsSync(join(process.env.HOME, "record"))) {
  const cwd = process.cwd();
  const root =
    resumed && resume.endsWith(".jsonl")
      ? dirname(resume)
      : join(
          process.env.HOME,
          ".claude",
          "projects",
          cwd.replace(/[^a-z0-9]/gi, "-"),
        );
  mkdirSync(root, { recursive: true });
  const row = {
    type: "user",
    cwd,
    sessionId: session,
    message: { content: "Saved words" },
  };
  appendFileSync(join(root, `${session}.jsonl`), `${JSON.stringify(row)}\n`);
}
if (prompt.includes("Noisy hook")) {
  console.error("hidden hook error".repeat(160000));
  console.log(
    JSON.stringify({
      type: "system",
      subtype: "hook_response",
      output: "hidden".repeat(400000),
    }),
  );
}
if (prompt.includes("Broken hook")) {
  console.error("hidden hook failure");
  process.exit(1);
}
if (prompt.includes("Wrong mode")) init.permissionMode = "bypassPermissions";
say(codex ? { type: "thread.started", thread_id: session } : init);
if (prompt.includes("Show steps"))
  say({
    type: "assistant",
    message: {
      content: [
        {
          type: "tool_use",
          name: "Bash",
          input: { command: "cat hidden.file" },
        },
        {
          type: "tool_use",
          name: "mcp__hidden__sample",
          input: { query: "hidden terms" },
        },
        { type: "text", text: "hidden words" },
      ],
    },
  });
const path = prompt.match(/turn-[\w-]+\/questions\.json/)?.[0];
if (path && prompt.includes("Ask twice") && !prompt.includes("was cut off")) {
  const options = [{ label: "Today" }, { label: "Tomorrow" }];
  writeFileSync(
    path,
    JSON.stringify([
      { prompt: "When?", options },
      { prompt: "Backup day?", options },
    ]),
  );
  writeFileSync(`${message}.asked`, "");
}
if (prompt.includes("Measure") && !codex) {
  for (const output_tokens of [1, 3])
    say({
      type: "assistant",
      message: {
        id: "same",
        usage: { input_tokens: 5, cache_read_input_tokens: 2, output_tokens },
        content: [],
      },
    });
  writeFileSync(`${message}.measured`, "");
}
const denials = [];
// "Run: <command>" needs permission. Claude Code asks its host, or refuses.
await Promise.all(
  Array.from(prompt.matchAll(/^Run: (.*)$/gm), async ([, command]) => {
    const input = { command };
    let answer = { behavior: "deny", message: "nobody" };
    if (args.includes("--permission-prompt-tool")) {
      const request_id = crypto.randomUUID();
      say({
        type: "control_request",
        request_id,
        request: { subtype: "can_use_tool", tool_name: "Bash", input },
      });
      answer = await new Promise((resolve) => {
        permissions.set(request_id, resolve);
        // A closed input refuses, as in Claude Code.
        process.stdin.once("end", () => resolve({ behavior: "deny" }));
      });
    }
    appendFileSync(`${message}.permission`, `${JSON.stringify(answer)}\n`);
    if (answer.behavior === "allow")
      appendFileSync(`${message}.ran`, `${answer.updatedInput.command}\n`);
    else denials.push({ tool_name: "Bash", tool_input: input });
  }),
);
if (prompt.includes("Hold here")) {
  while (!existsSync(`${message}.go`)) {
    if (parent !== process.ppid) {
      if (!prompt.includes("Stay alive") || prompt.includes("was cut off"))
        process.exit(0);
      writeFileSync(`${message}.orphan`, "");
      await sleep(1400);
      writeFileSync(`${message}.finished`, "");
      process.exit(0);
    }
    await sleep(30);
  }
}
if (prompt.includes("Return a set")) {
  const entries = ["a", "b", "c"].map((letter) => {
    const path = join(turn, `${letter}.txt`);
    writeFileSync(path, letter);
    return { path };
  });
  writeFileSync(join(turn, "send.json"), JSON.stringify(entries));
}
if (prompt.includes("Return private file")) {
  const path = join(turn, "copy.pdf");
  writeFileSync(path, readFileSync(join(turn, "in", "01.pdf")));
  writeFileSync(join(turn, "send.json"), JSON.stringify({ path }));
}
if (prompt.includes("Crash on release")) process.exit(1);
if (codex) {
  say({
    type: "item.completed",
    item: { type: "agent_message", text: "Done" },
  });
  // Codex reports the whole conversation, including earlier invocations.
  const totals = join(process.env.HOME, `${session}.turns`);
  appendFileSync(totals, "x");
  const n = readFileSync(totals).length;
  say({
    type: "turn.completed",
    usage: {
      input_tokens: 53 * n,
      cached_input_tokens: 50 * n,
      output_tokens: 7 * n,
    },
  });
  if (prompt.includes("Error after answer")) process.exit(1);
  process.exit(0);
}
const result = (text, failed = false) =>
  say({
    type: "result",
    subtype: failed ? "error" : "success",
    is_error: failed,
    ...(denials.length && { permission_denials: denials }),
    ...(prompt.includes("Denied") && {
      permission_denials: [{ tool_name: "Bash", tool_input: "hidden input" }],
    }),
    result: text,
    duration_ms: 73,
    total_cost_usd: 200,
    model_usage_since_last_result: {
      "claude-sample": {
        inputTokens: 4,
        cacheCreationInputTokens: 1,
        cacheReadInputTokens: 3,
        outputTokens: 2,
        costUSD: 0.125,
      },
    },
  });
if (prompt.includes("Denied with answer")) {
  say({
    type: "result",
    subtype: "success",
    is_error: true,
    permission_denials: [{ tool_name: "Bash", tool_input: "hidden input" }],
    result: "I could still answer",
  });
  process.exit(1);
}
if (prompt.includes("Denied without answer")) {
  result("hidden diagnostic", true);
  process.exit(1);
}
if (prompt.startsWith("/compact") && (own || args.includes("--safe-mode"))) {
  say({ type: "system", subtype: "compact_boundary" });
  say({ type: "user", message: { content: "private summary" } });
  result("");
} else result("Done");
if (prompt.includes("Error after answer")) process.exit(1);
if (pending.length) {
  if (!process.stdin.readableEnded)
    await new Promise((resolve) => process.stdin.once("end", resolve));
  say(init);
  for (const row of pending) say({ ...row, isReplay: true });
  if (prompt.includes("Fail late")) {
    result("private usage limit", true);
    process.exit(1);
  }
  if (prompt.includes("Exit late")) process.exit(0);
  result("Also done");
}
