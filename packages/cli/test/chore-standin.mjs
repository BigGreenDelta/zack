import assert from "node:assert/strict";
import { readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

export async function chore(args, flag, text) {
  const say = (row) => console.log(JSON.stringify(row));
  assert.deepEqual(readdirSync("."), []);
  assert.equal(flag("--tools"), "");
  assert.equal(flag("--setting-sources"), "");
  assert.equal(flag("--permission-prompts"), "none");
  assert.equal(flag("--permission-mode"), "dontAsk");
  assert.equal(flag("--output-format"), "stream-json");
  assert.deepEqual(JSON.parse(flag("--json-schema")), { type: "object" });
  assert.deepEqual(JSON.parse(flag("--settings")), { disableAllHooks: true });
  for (const option of [
    "-p",
    "--verbose",
    "--restricted",
    "--strict-mcp-config",
    "--disable-slash-commands",
    "--no-chrome",
  ])
    assert(args.includes(option));
  for (const option of [
    "--resume",
    "--session-id",
    "--mcp-config",
    "--plugin-dir",
  ])
    assert(!args.includes(option));
  assert.equal(process.env.ENABLE_CLAUDEAI_MCP_SERVERS, "false");
  assert.equal(process.env.CLAUDE_CODE_DISABLE_ARTIFACT, "1");
  assert.equal(process.env.CLAUDE_CODE_DISABLE_ATTACHMENTS, "1");
  assert(!args.join(" ").includes("private"));
  assert(text.includes("private instructions\n\nprivate data"));
  const tools = text.includes("empty") ? [] : ["StructuredOutput"];
  if (text.includes("extra")) tools.push("Bash");
  const plugins = ["agents-md", "telemetry", "privacy"].map((name) => ({
    name,
    source: `${name}@builtin`,
  }));
  if (text.includes("external"))
    plugins.push({ name: "other", source: "other@builtin.example" });
  say({
    type: "system",
    subtype: "init",
    tools,
    plugins,
    mcp_servers: text.includes("server") ? [{ name: "other" }] : [],
    skills: text.includes("skill") ? ["other"] : [],
    permissionMode: "dontAsk",
  });
  if (flag("--disallowedTools") === "*") {
    say({
      type: "result",
      subtype: "error_max_turns",
      is_error: true,
      errors: ["Reached maximum number of turns"],
    });
    process.exit(1);
  }
  assert.equal(flag("--disallowedTools"), "mcp__*");
  assert.equal(flag("--max-turns"), "2");
  if (text.includes("extra") || text.includes("hang")) {
    writeFileSync(join(process.env.HOME, "running"), process.cwd());
    process.on("SIGTERM", () => {});
    await new Promise((resolve) => setTimeout(resolve, 60_000));
  }
  if (text.includes("limit")) {
    say({
      type: "rate_limit_event",
      rate_limit_info: { status: "rejected", resetsAt: 1893456000 },
    });
    say({ type: "result", is_error: true, result: "Usage limit reached" });
    return;
  }
  if (text.includes("out")) {
    console.error(text);
    say({ type: "result", is_error: true, result: "Not signed in" });
    return;
  }
  const answer = {
    model: flag("--model"),
    corrected: text.startsWith("private note"),
  };
  say({
    type: "result",
    is_error: false,
    num_turns: 2,
    result: "ignored",
    structured_output: text.includes("string")
      ? JSON.stringify(answer)
      : answer,
  });
}
