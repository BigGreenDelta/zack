import assert from "node:assert/strict";
import { readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

export async function chore(args, flag, text) {
  const say = (row) => console.log(JSON.stringify(row));
  assert.deepEqual(readdirSync("."), []);
  assert.equal(flag("--tools"), "");
  assert.equal(flag("--disallowedTools"), "*");
  assert.equal(flag("--setting-sources"), "");
  assert.equal(flag("--permission-prompts"), "none");
  assert.equal(flag("--permission-mode"), "dontAsk");
  assert.equal(flag("--max-turns"), "1");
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
  assert(text.startsWith("private instructions\n\nprivate data"));
  const tools = text.includes("extra") ? ["Bash"] : [];
  say({ type: "system", subtype: "init", tools, permissionMode: "dontAsk" });
  if (tools.length || text.includes("hang")) {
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
  say({
    type: "result",
    is_error: false,
    result: "ignored",
    structured_output: {
      model: flag("--model"),
      corrected: text.endsWith("private note"),
    },
  });
}
