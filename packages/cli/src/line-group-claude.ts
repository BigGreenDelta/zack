import { resolve } from "node:path";
import { claudeHome } from "./hook-events.ts";
import {
  AgentFailed,
  claudeEnv,
  jsonLines,
  type RunInput,
  runProgram,
} from "./line-agents.ts";

import { claudeSteps, claudeText, type Step } from "./line-steps.ts";

const tools = ["Read", "Glob", "Grep", "Edit", "Write", "WebSearch"];

type Turn = Pick<
  RunInput,
  | "session"
  | "signal"
  | "beforeInput"
  | "onStep"
  | "onSaid"
  | "onSession"
  | "prompt"
> & { cwd: string; instruction: string };

export type GroupProgram = (turn: Turn) => Promise<string>;

// The sign-in lives in secure storage. Reading the rest of the user's
// configuration would put the account email in the first message.
function groupEnv(config: string) {
  const env = claudeEnv();
  for (const name of Object.keys(env))
    if (name.startsWith("ZACK_")) delete env[name];
  return {
    ...env,
    CLAUDE_CONFIG_DIR: config,
    CLAUDE_SECURESTORAGE_CONFIG_DIR: resolve(claudeHome()),
    CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS: "1",
  };
}

export function groupClaude(program: string, config: string): GroupProgram {
  return async ({
    cwd,
    prompt,
    instruction,
    session,
    signal,
    beforeInput,
    onSession,
    onStep,
    onSaid,
  }) => {
    const args = [
      "-p",
      "--output-format",
      "stream-json",
      "--verbose",
      "--restricted",
      "--setting-sources",
      "",
      "--settings",
      JSON.stringify({ disableAllHooks: true }),
      "--disable-slash-commands",
      "--strict-mcp-config",
      "--mcp-config",
      JSON.stringify({ mcpServers: {} }),
      "--no-chrome",
      "--permission-mode",
      "dontAsk",
      "--permission-prompts",
      "none",
      "--tools",
      tools.join(","),
      "--allowedTools",
      "Read(./**),Edit(./**),WebSearch",
      "--system-prompt",
      instruction,
      session.started ? "--resume" : "--session-id",
      session.id,
    ];
    let saved: Promise<void> | undefined;
    let unsafe = false;
    // Text is a progress update only once another tool follows it.
    const pending: Step[] = [];
    let answer: string | undefined;
    let error = "";
    const ended = await runProgram(
      program,
      args,
      {
        cwd,
        beforeInput,
        env: groupEnv(config),
        signal,
        input: prompt,
        killImmediately: true,
      },
      (child, stop) =>
        jsonLines(child, { signal }, (row) => {
          if (row.type === "system" && row.subtype === "init") {
            if (
              row.permissionMode !== "dontAsk" ||
              !Array.isArray(row.tools) ||
              !row.tools.every((name) => tools.includes(name)) ||
              !Array.isArray(row.mcp_servers) ||
              row.mcp_servers.length
            ) {
              unsafe = true;
              stop();
              return true;
            }
            if (!saved) {
              saved = onSession(session.id);
              saved.catch(stop);
            }
          } else if (row.type === "result") {
            if (row.is_error) error = String(row.result || row.errors || "");
            else if (
              saved &&
              row.is_error === false &&
              typeof row.result === "string"
            )
              answer = row.result;
          } else if (
            saved &&
            !unsafe &&
            !signal.aborted &&
            answer === undefined
          ) {
            for (const text of claudeText(row)) onSaid?.(text);
            for (const step of claudeSteps(row)) {
              if (step.said) {
                pending.push(step);
                if (pending.length > 7) pending.shift();
              } else {
                for (const word of pending.splice(0)) onStep?.(word);
                onStep?.(step);
              }
            }
          }
        }),
    );
    await saved;
    if (unsafe) throw new AgentFailed("listener.moreTools");
    if (ended.code === 0 && answer !== undefined) return answer;
    const detail = ended.stderr + error;
    // A kill may leave a new transcript just before init was recorded.
    if (
      !saved &&
      (session.started
        ? /no conversation found/i.test(detail)
        : detail.includes(`Session ID ${session.id} is already in use`))
    )
      throw new AgentFailed("listener.codexLost");
    throw new AgentFailed("listener.claudeFailed");
  };
}
