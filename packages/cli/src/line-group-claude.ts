import { readFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { scrubSecrets } from "@zack/core/credential";
import { claudeHome } from "./hook-events.ts";
import {
  AgentFailed,
  claudeEnv,
  failureDetail,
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
> & { cwd: string; instruction: string; job?: "group" | "webhook" };

export type GroupProgram = (turn: Turn) => Promise<string>;

// With a stored sign-in Claude Code fetches the account's profile and puts
// its email in the first message, whatever configuration it has. A token from
// the environment has no profile. This command renews an old one, without a
// model.
export async function signIn(
  program: string,
  config: string,
  signal: AbortSignal,
): Promise<Record<string, string>> {
  const known = await readFile(join(config, ".claude.json"), "utf8").catch(
    () => "{}",
  );
  if (JSON.parse(known).oauthAccount)
    throw new AgentFailed("listener.claudeFailed", "exit 1: Not signed in");
  const env = claudeEnv();
  if (
    env.CLAUDE_CODE_OAUTH_TOKEN ||
    env.ANTHROPIC_API_KEY ||
    env.ANTHROPIC_AUTH_TOKEN
  )
    return {};
  await runProgram(
    program,
    ["auth", "status"],
    { cwd: config, env, signal, input: "", killImmediately: true },
    (child) => child.stdout?.resume(),
  );
  try {
    const path = join(resolve(claudeHome()), ".credentials.json");
    const token = JSON.parse(await readFile(path, "utf8")).claudeAiOauth
      .accessToken;
    if (typeof token === "string" && token)
      return { CLAUDE_CODE_OAUTH_TOKEN: token };
  } catch {
    // Do not quote the file.
  }
  throw new AgentFailed("listener.claudeFailed", "exit 1: Not signed in");
}

// The stored sign-in stays out of reach, so nothing can fall back to it.
function groupEnv(config: string, token: Record<string, string>) {
  const env = claudeEnv();
  for (const name of Object.keys(env))
    if (name.startsWith("ZACK_")) delete env[name];
  return {
    ...env,
    ...token,
    CLAUDE_CONFIG_DIR: config,
    CLAUDE_SECURESTORAGE_CONFIG_DIR: config,
    CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS: "1",
  };
}

export function groupClaude(program: string, config: string): GroupProgram {
  return async ({
    cwd,
    job,
    prompt,
    instruction,
    session,
    signal,
    beforeInput,
    onSession,
    onStep,
    onSaid,
  }) => {
    const allowed = job === "webhook" ? ["WebSearch"] : tools;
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
      allowed.join(","),
      "--allowedTools",
      job === "webhook" ? "WebSearch" : "Read(./**),Edit(./**),WebSearch",
      ...(job ? ["--no-session-persistence"] : []),
      "--system-prompt",
      instruction,
      !job && session.started ? "--resume" : "--session-id",
      session.id,
    ];
    const token = await signIn(program, config, signal);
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
        env: groupEnv(config, token),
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
              !row.tools.every((name) => allowed.includes(name)) ||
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
            !job &&
            saved &&
            !unsafe &&
            !signal.aborted &&
            answer === undefined
          ) {
            for (const text of claudeText(row)) onSaid?.(text);
            for (const step of claudeSteps(row, scrubSecrets)) {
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
    throw new AgentFailed(
      "listener.claudeFailed",
      failureDetail(ended.code, detail),
    );
  };
}
