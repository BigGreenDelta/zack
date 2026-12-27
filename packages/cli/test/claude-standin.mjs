#!/usr/bin/env node
// Stands in for the `claude` program: it reads the flags zack line gives it,
// keeps its conversations in a file, and does what the message says.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { readPrompt } from "./line-input.mjs";

const args = process.argv.slice(2);
if (args.includes("--help")) {
  console.log(
    process.env.TZ === "OLD"
      ? "--tools --print"
      : "--restricted --strict-mcp-config --setting-sources --permission-prompts --tools",
  );
  process.exit(0);
}
if (args[0] === "auth") {
  const own =
    process.env.CLAUDE_CONFIG_DIR ?? join(process.env.HOME, ".claude");
  const path = join(own, ".credentials.json");
  const saved = JSON.parse(readFileSync(path, "utf8"));
  saved.claudeAiOauth.accessToken += "-renewed";
  writeFileSync(path, JSON.stringify(saved));
  process.exit(0);
}
const flag = (name) => args[args.indexOf(name) + 1];
const text = await readPrompt(args);
const home = process.env.HOME;
if (
  args.includes("--no-session-persistence") &&
  !args.includes("--session-id")
) {
  const { chore } = await import("./chore-standin.mjs");
  await chore(args, flag, text);
  process.exit(0);
}
const known = join(home, "conversations.json");
const sessions = existsSync(known)
  ? JSON.parse(readFileSync(known, "utf8"))
  : {};
const resumed = args.includes("--resume");
const id = resumed ? flag("--resume") : flag("--session-id");
if (!resumed && sessions[id]) {
  console.error(`Error: Session ID ${id} is already in use.`);
  process.exit(1);
}
if (resumed && !sessions[id]) {
  const error = `No conversation found with session ID: ${id}`;
  console.error(error);
  if (args.includes("--input-format"))
    console.log(
      JSON.stringify({
        type: "result",
        subtype: "error_during_execution",
        is_error: true,
        errors: [error],
      }),
    );
  process.exit(1);
}
sessions[id] = [...(sessions[id] ?? []), text];
writeFileSync(known, JSON.stringify(sessions));
writeFileSync(
  join(home, "last-run.json"),
  JSON.stringify({ args, env: process.env, cwd: process.cwd(), text }),
);
const say = (row) => console.log(JSON.stringify(row));
const tools = flag("--tools").split(",").filter(Boolean);
if (JSON.parse(flag("--mcp-config")).mcpServers.zack)
  tools.push("mcp__zack__run");
if (text.includes("offer more")) tools.push("Bash");
if (!text.includes("skip init"))
  say({
    type: "system",
    subtype: "init",
    tools,
    permissionMode: "dontAsk",
    mcp_servers: text.includes("extra server") ? [{ name: "other" }] : [],
  });
if (text === "group steps" || text === "group silence") {
  const end = text === "group steps" ? "Bearer abcdefghijkl" : "[[no-reply]]";
  const assistant = (content) =>
    say({ type: "assistant", message: { role: "assistant", content } });
  assistant([
    { type: "thinking", thinking: "private thought" },
    { type: "text", text: `${"a".repeat(107)} ${end}` },
    {
      type: "tool_use",
      name: "Read",
      input: { file_path: "/privateMarker/file" },
    },
  ]);
  say({
    type: "user",
    message: { content: [{ type: "tool_result", content: "private result" }] },
  });
  assistant([{ type: "text", text: "final words" }]);
}
if (text.includes("hang") || text.includes("offer more")) {
  setTimeout(() => {}, 60_000);
} else if (text.includes("break")) {
  say({ type: "result", is_error: true, result: "Not signed in" });
  process.exitCode = 1;
} else
  say({
    type: "result",
    is_error: false,
    result: `Message ${sessions[id].length}`,
  });
