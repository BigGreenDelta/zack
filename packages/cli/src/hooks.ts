import { spawn, spawnSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { lstat, readFile, realpath, stat } from "node:fs/promises";
import { homedir, hostname } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import type { OpInput, OpOutput } from "@zack/core";
import { isLanguage, t } from "@zack/i18n";
import {
  getConfig,
  getCredentials,
  hookCredentials,
  invoke,
  profile,
  readJson,
} from "./client.ts";
import { Usage } from "./commands.ts";
import { mkdir, open, rename, rm, writeFile } from "./home-fs.ts";
import { shouldSilence } from "./hook-events.ts";
import { hookCache } from "./hook-runtime.ts";

const harnesses = {
  claude: {
    path: () =>
      join(
        process.env.CLAUDE_CONFIG_DIR ?? join(homedir(), ".claude"),
        "settings.json",
      ),
    entries: [
      ["PreToolUse", "^AskUserQuestion$", 36],
      ["PermissionRequest", "^(?!AskUserQuestion$).*$", 8],
      [
        "Notification",
        "elicitation_dialog|elicitation_url_dialog|agent_needs_input",
        8,
      ],
    ],
  },
  codex: {
    path: () =>
      join(process.env.CODEX_HOME ?? join(homedir(), ".codex"), "hooks.json"),
    entries: [["PermissionRequest", undefined, 8]],
  },
  gemini: {
    path: () =>
      join(
        process.env.GEMINI_CLI_HOME ?? homedir(),
        ".gemini",
        "settings.json",
      ),
    entries: [["Notification", "ToolPermission", 8000]],
  },
} as const;

type Harness = keyof typeof harnesses;
type Handler = { command?: string; [key: string]: unknown };
type Group = { hooks: Handler[]; [key: string]: unknown };
type Config = { hooks?: Record<string, Group[]>; [key: string]: unknown };

export function hookCommand(args: string[]) {
  const script = resolve(process.argv[1]);
  if (process.platform !== "win32") {
    const quote = (arg: string) => `'${arg.replaceAll("'", "'\\''")}'`;
    return [quote(process.execPath), quote(script), ...args].join(" ");
  }
  // The CLI install on Windows requires node (or Bun for source runs) on PATH.
  // Leave the executable bare so both PowerShell and Cmd invoke it directly.
  return [basename(process.execPath), `"${script}"`, ...args].join(" ");
}

function commandFor(harness: Harness) {
  return hookCommand(["__zack-request-hook", harness, profile()]);
}

export function requestHookEntries(harness: Harness, connected = false) {
  return harnesses[harness].entries.map(([event, matcher, timeout]) => ({
    event,
    group: {
      ...(matcher ? { matcher } : {}),
      hooks: [
        {
          type: "command",
          timeout,
          command: commandFor(harness) + (connected ? " connect" : ""),
          ...(harness === "gemini" ? { name: "zack-request" } : {}),
        },
      ],
    },
  }));
}

export async function changeHooks(action: "install" | "remove") {
  const changed: string[] = [];
  for (const harness of Object.keys(harnesses) as Harness[]) {
    const { path } = harnesses[harness];
    const configured = path();
    const actual = await realpath(configured).catch(
      async (error: NodeJS.ErrnoException) => {
        if (error.code !== "ENOENT") throw error;
        const link = await lstat(configured).catch(
          (failure: NodeJS.ErrnoException) => {
            if (failure.code !== "ENOENT") throw failure;
            return undefined;
          },
        );
        if (link?.isSymbolicLink())
          throw new Usage(
            `Repair the dangling config link at ${configured} before changing hooks.`,
          );
        return null;
      },
    );
    if (
      !actual &&
      (action === "remove" ||
        spawnSync(harness, ["--version"], { stdio: "ignore", timeout: 5000 })
          .status !== 0)
    )
      continue;
    const file = actual ?? configured;
    const config: Config = actual
      ? JSON.parse(await readFile(file, "utf8"))
      : {};
    const before = JSON.stringify(config);
    config.hooks ??= {};
    for (const { event, group } of requestHookEntries(harness)) {
      const current = config.hooks[event] ?? [];
      const marker = new RegExp(
        ` __zack-request-hook ${harness}(?: [a-zA-Z0-9_-]+)?$`,
      );
      const owned = (handler: Handler) => marker.test(handler.command ?? "");
      const groups = current.flatMap((group) => {
        if (!group.hooks.some(owned)) return [group];
        const kept = group.hooks.filter((handler) => !owned(handler));
        return kept.length ? [{ ...group, hooks: kept }] : [];
      });
      if (action === "install") groups.push(group);
      if (groups.length) config.hooks[event] = groups;
      else if (current.length) delete config.hooks[event];
    }
    if (!Object.keys(config.hooks).length) delete config.hooks;
    if (before === JSON.stringify(config)) continue;
    await mkdir(dirname(file), { recursive: true, mode: 0o700 });
    const temp = `${file}.zack-${randomUUID()}`;
    try {
      await writeFile(temp, `${JSON.stringify(config, null, 2)}\n`, {
        flag: "wx",
        mode: 0o600,
      });
      await rename(temp, file);
    } finally {
      await rm(temp, { force: true });
    }
    changed.push(file);
  }
  return changed;
}

type Hook = {
  cursor_version?: string;
  hook_event_name?: string;
  session_id?: string;
  cwd?: string;
  tool_name?: string;
  tool_use_id?: string;
  turn_id?: string;
  notification_type?: string;
  transcript_path?: string;
  tool_input?: {
    questions?: {
      question: string;
      multiSelect?: boolean;
      options: { label: string }[];
    }[];
  };
};

/** A prompt only its terminal can answer, and where its session writes. */
export type TerminalPrompt = {
  card: OpInput<"request.prompt">;
  transcript?: string;
};

/** How long a person has to answer in the terminal before a card is made. */
const patience = { settle: 2_000, wait: 60_000, poll: 5_000 };

/**
 * Whether the session wrote an entry after `from`. A hook is not told that
 * its prompt was answered, but the session then goes on, and its transcript
 * grows by the tool's result or the next message. Lines without a timestamp
 * are the harness's own bookkeeping. Nothing read here leaves the machine.
 */
async function wroteSince(path: string, from: number) {
  const size = (await stat(path).catch(() => null))?.size ?? from;
  if (size === from) return false;
  if (size < from) return true;
  const file = await open(path, "r");
  try {
    const bytes = Buffer.alloc(Math.min(size - from, 1024 * 1024));
    const { bytesRead } = await file.read(bytes, 0, bytes.length, from);
    return bytes
      .subarray(0, bytesRead)
      .toString("utf8")
      .split("\n")
      .filter((line) => line.trim())
      .some((line) => {
        try {
          return !!JSON.parse(line).timestamp;
        } catch {
          return true;
        }
      });
  } finally {
    await file.close();
  }
}

/**
 * Makes the card for a terminal prompt that nobody answered within `wait`.
 * Runs in its own process: the hook itself must return at once.
 */
export async function reportUnanswered(
  { card, transcript }: TerminalPrompt,
  { settle, wait, poll } = patience,
) {
  // The harness still writes the call it asks about.
  await delay(settle);
  const from = transcript
    ? ((await stat(transcript).catch(() => null))?.size ?? 0)
    : 0;
  for (const end = Date.now() + wait; Date.now() < end; ) {
    await delay(Math.min(poll, Math.max(1, end - Date.now())));
    if (transcript && (await wroteSince(transcript, from))) return;
  }
  // No budget here: an access token that ran out meanwhile is renewed.
  const credential = await getCredentials();
  if (!credential) return;
  try {
    await invoke(credential, "request.prompt", card);
  } catch (error) {
    // A server from before `since` refuses a field it does not know.
    if (!isValidation(error)) throw error;
    const { since: _since, ...known } = card;
    await invoke(credential, "request.prompt", known);
  }
}

const isValidation = (error: unknown) =>
  error instanceof Error && "code" in error && error.code === "validation";

function reportLater(harness: Harness, prompt: TerminalPrompt) {
  const child = spawn(
    process.execPath,
    [process.argv[1], "__zack-request-hook", harness, profile(), "unanswered"],
    { detached: true, stdio: ["pipe", "ignore", "ignore"], windowsHide: true },
  );
  child.on("error", () => undefined);
  child.unref();
  return new Promise<void>((done) => {
    child.stdin.on("error", () => done());
    child.stdin.end(JSON.stringify(prompt), () => done());
  });
}

export async function reportHook(
  harness: Harness,
  raw: string,
  later: (harness: Harness, prompt: TerminalPrompt) => unknown = reportLater,
) {
  const input: Hook = JSON.parse(raw);
  if (
    !input ||
    shouldSilence(
      harness === "claude" ? "claude-code" : harness,
      input.cursor_version,
    )
  )
    return;
  const event = input.hook_event_name;
  if (!input.session_id || !input.cwd || !event) return;
  const isQuestion =
    harness === "claude" &&
    event === "PreToolUse" &&
    input.tool_name === "AskUserQuestion";
  if (!isQuestion && event !== "PermissionRequest" && event !== "Notification")
    return;

  // Signed in at all? A prompt for the terminal needs no token here.
  const { url, token, connected } = await getConfig();
  if (!url || !(token || connected)) return;
  const questions = isQuestion ? input.tool_input?.questions : undefined;
  const single =
    questions?.length === 1 && !questions[0].multiSelect
      ? questions[0]
      : undefined;
  const tool = input.tool_name?.match(/^[a-zA-Z0-9_]{1,60}$/)?.[0];
  const brief = await readJson(join(hookCache(), "brief.json")).catch(
    () => null,
  );
  const language = isLanguage(brief?.recipientLanguage)
    ? brief.recipientLanguage
    : "en";
  const label =
    event === "PermissionRequest" ||
    input.notification_type === "ToolPermission"
      ? t(language, "runner.permission", { suffix: tool ? ` (${tool})` : "" })
      : isQuestion
        ? t(language, "runner.claudeQuestion")
        : t(language, "runner.openSession");
  const key = createHash("sha256")
    .update(
      JSON.stringify([
        input.session_id,
        input.cwd,
        event,
        input.tool_use_id,
        input.turn_id,
        input.notification_type,
        input.tool_name,
        // Use a digest solely for deduplication. Never send the tool's raw arguments.
        input.tool_input,
        isQuestion ? null : Math.floor(Date.now() / 60_000),
      ]),
    )
    .digest("hex");
  const card: OpInput<"request.prompt"> = {
    harness,
    key,
    machine: hostname().slice(0, 120),
    cwd: input.cwd.slice(-240),
    session: input.session_id.slice(0, 120),
    label,
    since: new Date().toISOString(),
  };
  const terminal = () =>
    later(harness, { card, transcript: input.transcript_path });
  if (!single) {
    await terminal();
    return;
  }
  const credential = await hookCredentials(AbortSignal.timeout(3000)).catch(
    () => null,
  );
  if (!credential) {
    await terminal();
    return;
  }
  let row: OpOutput<"request.prompt">;
  try {
    const { since: _since, ...asked } = card;
    row = (await invoke(credential, "request.prompt", {
      ...asked,
      label: single.question,
      choices: single.options.map((option) => option.label),
    })) as OpOutput<"request.prompt">;
  } catch (error) {
    // Zack cannot show this question: it stays the terminal's.
    if (isValidation(error)) await terminal();
    return;
  }
  if (!row.prompt?.interactive) return;
  while (row.state === "pending") {
    row = (await invoke(credential, "request.wait", {
      id: row.id,
    })) as OpOutput<"request.prompt">;
  }
  if (row.state !== "answered" || !row.answer) return;
  return {
    hookSpecificOutput: {
      hookEventName: "PreToolUse",
      permissionDecision: "allow",
      updatedInput: { questions, answers: { [single.question]: row.answer } },
    },
  };
}

export function isHarness(value: string): value is Harness {
  return Object.hasOwn(harnesses, value);
}
