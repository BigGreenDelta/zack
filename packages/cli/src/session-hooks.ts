import { randomUUID } from "node:crypto";
import {
  chmod,
  lstat,
  mkdir,
  readFile,
  realpath,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import {
  type SkillSetClient,
  skillSetClients,
  skillsRootFor,
} from "./skill-set.ts";

/** Hard byte budget for the combined base-skill + prime context injected by the hook. */
export const SESSION_HOOK_BYTE_BUDGET = 8192;

const hookMarker = "zack/session-start.sh";

export type HookPlanEntry = {
  client: SkillSetClient;
  configPath: string;
  event: string;
  action: "add" | "update" | "current";
  entry: Record<string, unknown>;
  note?: string;
};

export type HookPlan = {
  scriptPath: string;
  byteBudget: number;
  entries: HookPlanEntry[];
};

export type HookApplyResult = {
  client: SkillSetClient;
  configPath: string;
  state: "installed" | "updated" | "current" | "removed" | "missing" | "failed";
  entry?: Record<string, unknown>;
  error?: string;
};

export function hookScriptPath() {
  const root = process.env.XDG_CONFIG_HOME || join(homedir(), ".config");
  return join(root, "zack", "session-start.sh");
}

export function hookConfigPath(client: SkillSetClient): string {
  const home = homedir();
  if (client === "claude-code") {
    return join(
      process.env.CLAUDE_CONFIG_DIR || join(home, ".claude"),
      "settings.json",
    );
  }
  if (client === "codex") {
    return join(process.env.CODEX_HOME || join(home, ".codex"), "hooks.json");
  }
  if (client === "gemini") {
    return join(
      process.env.GEMINI_CLI_HOME || home,
      ".gemini",
      "settings.json",
    );
  }
  return join(home, ".cursor", "hooks.json");
}

function shellQuote(value: string) {
  return `'${value.replaceAll("'", "'\\''")}'`;
}

function isZackHookCommand(command: unknown): boolean {
  return typeof command === "string" && command.includes(hookMarker);
}

/**
 * Generates a pure POSIX shell + curl session-start hook script.
 * - Zero dependency beyond /bin/sh, curl, sed, awk, head, cat (POSIX standard utilities).
 * - Short timeouts (2s connect, 3s total), silent exit ({} + exit 0) when unreachable or unconfigured.
 * - Passes token to curl on stdin (-H @-) and never prints it to stdout or stderr.
 * - Enforces SESSION_HOOK_BYTE_BUDGET on the injected context string with clean UTF-8 truncation.
 */
export function renderSessionStartScript(): string {
  return `#!/bin/sh
# Managed by Zack (zack skills install --hooks).
# Injects the Zack base skill and current prime snapshot within ${SESSION_HOOK_BYTE_BUDGET} bytes.
# Dependencies: POSIX sh + curl. Never blocks on unreachable servers; never prints tokens.

set -u
trap '' PIPE

CLIENT="\${1:-claude-code}"
SKILL_PATH="\${2:-}"
MAX_BYTES=${SESSION_HOOK_BYTE_BUDGET}

silent_exit() {
  printf '{}\\n' 2>/dev/null || true
  exit 0
}

command -v curl >/dev/null 2>&1 || silent_exit

CFG_ROOT="\${XDG_CONFIG_HOME:-$HOME/.config}/zack"
PROFILE="\${ZACK_PROFILE:-default}"
if [ "$PROFILE" = "default" ]; then
  CFG_FILE="$CFG_ROOT/config.json"
else
  CFG_FILE="$CFG_ROOT/profile-$PROFILE.json"
fi

SAVED_URL=""
SAVED_TOKEN=""
if [ -r "$CFG_FILE" ] && [ ! -L "$CFG_FILE" ]; then
  SAVED_URL=$(sed -n 's/.*"url"[[:space:]]*:[[:space:]]*"\\([^"]*\\)".*/\\1/p' "$CFG_FILE" 2>/dev/null | head -n 1)
  SAVED_TOKEN=$(sed -n 's/.*"token"[[:space:]]*:[[:space:]]*"\\([^"]*\\)".*/\\1/p' "$CFG_FILE" 2>/dev/null | head -n 1)
fi

ENV_URL="\${ZACK_URL:-}"
URL="\${ENV_URL:-$SAVED_URL}"
URL="\${URL%/}"
TOKEN="\${ZACK_TOKEN:-}"
if [ -z "$TOKEN" ]; then
  if [ -z "$ENV_URL" ] || [ "\${ENV_URL%/}" = "\${SAVED_URL%/}" ]; then
    TOKEN="$SAVED_TOKEN"
  fi
fi

[ -n "$URL" ] && [ -n "$TOKEN" ] || silent_exit

PRIME_RAW=$(
  printf 'Authorization: Bearer %s\\n' "$TOKEN" | \\
    curl -fsS --connect-timeout 2 --max-time 3 \\
      -H @- \\
      -H 'Content-Type: application/json' \\
      -H 'X-Zack-Via: hook' \\
      --data '{}' \\
      "$URL/api/v1/op/prime" 2>/dev/null
) || silent_exit

case "$PRIME_RAW" in
  *'"ok":true'*) ;;
  *) silent_exit ;;
esac

SKILL_TEXT=""
if [ -n "$SKILL_PATH" ] && [ -r "$SKILL_PATH" ]; then
  SKILL_TEXT=$(cat "$SKILL_PATH" 2>/dev/null || true)
fi
if [ -z "$SKILL_TEXT" ]; then
  SKILL_TEXT=$(curl -fsS --connect-timeout 2 --max-time 3 "$URL/skills/zack/SKILL.md" 2>/dev/null || true)
fi

DELIM="__ZACK_HOOK_SPLIT_9f4b2c__"
ESCAPED=$(
  {
    printf '%s\\n%s\\n%s' "$SKILL_TEXT" "$DELIM" "$PRIME_RAW"
  } | LC_ALL=C awk -v max="$MAX_BYTES" -v delim="$DELIM" '
    function trim_utf8(s, limit,    cut, ch) {
      if (length(s) <= limit) return s
      cut = substr(s, 1, limit)
      while (length(cut) > 0 && substr(cut, length(cut), 1) > "\\177") {
        cut = substr(cut, 1, length(cut) - 1)
      }
      return cut
    }
    function json_escape(s) {
      gsub(/\\\\/, "&&", s)
      gsub(/"/, "\\\\\\"", s)
      gsub(/\\r/, "\\\\r", s)
      gsub(/\\t/, "\\\\t", s)
      gsub(/\\n/, "\\\\n", s)
      gsub(/[\\001-\\010\\013\\014\\016-\\037]/, " ", s)
      return s
    }
    BEGIN { part = 0; skill = ""; prime = ""; s_seen = 0; p_seen = 0 }
    $0 == delim { part = 1; next }
    {
      if (part == 0) {
        skill = (s_seen ? skill "\\n" $0 : $0)
        s_seen = 1
      } else {
        prime = (p_seen ? prime "\\n" $0 : $0)
        p_seen = 1
      }
    }
    END {
      hdr = "\\n\\n## Current Zack prime snapshot\\n"
      note = "\\n[prime truncated to fit " max "-byte budget; call prime for full state]"
      skill = trim_utf8(skill, 4096)
      combined = skill hdr prime
      if (length(combined) > max) {
        keep = max - length(skill) - length(hdr) - length(note)
        if (keep > 0) {
          combined = skill hdr trim_utf8(prime, keep) note
        } else {
          combined = trim_utf8(combined, max)
        }
      }
      printf "%s", json_escape(combined)
    }
  ' 2>/dev/null
) || silent_exit

[ -n "$ESCAPED" ] || silent_exit

case "$CLIENT" in
  cursor)
    printf '{"additional_context":"%s"}\\n' "$ESCAPED" 2>/dev/null || true
    ;;
  claude-code|codex|gemini)
    printf '{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"%s"}}\\n' "$ESCAPED" 2>/dev/null || true
    ;;
  *)
    printf '{"additionalContext":"%s"}\\n' "$ESCAPED" 2>/dev/null || true
    ;;
esac
exit 0
`;
}

async function entryForClient(
  client: SkillSetClient,
  scriptPath: string,
): Promise<{ event: string; entry: Record<string, unknown>; note?: string }> {
  const skillPath = join(await skillsRootFor(client), "zack", "SKILL.md");
  const command = `${shellQuote(scriptPath)} ${client} ${shellQuote(skillPath)}`;
  if (client === "claude-code") {
    return {
      event: "SessionStart",
      entry: {
        matcher: "startup|resume|clear|compact",
        hooks: [{ type: "command", command, timeout: 5 }],
      },
    };
  }
  if (client === "codex") {
    return {
      event: "SessionStart",
      entry: {
        matcher: "startup|resume|compact",
        hooks: [
          {
            type: "command",
            command,
            timeout: 5,
            statusMessage: "Loading Zack context...",
          },
        ],
      },
      note: "Codex requires reviewing and trusting new hooks once in /hooks before they run.",
    };
  }
  if (client === "gemini") {
    return {
      event: "SessionStart",
      entry: {
        matcher: "*",
        hooks: [
          {
            name: "zack-session-start",
            type: "command",
            command,
            timeout: 5000,
          },
        ],
      },
    };
  }
  return {
    event: "sessionStart",
    entry: { command },
    note: "Cursor triggers sessionStart on new sessions; it has no post-compaction context hook.",
  };
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

async function resolveConfigFile(configured: string): Promise<{
  target: string;
  exists: boolean;
}> {
  try {
    return { target: await realpath(configured), exists: true };
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
    const link = await lstat(configured).catch((err: NodeJS.ErrnoException) =>
      err.code === "ENOENT" ? null : Promise.reject(err),
    );
    if (link?.isSymbolicLink()) {
      throw new Error(
        `Repair the dangling symlink at ${configured} before changing hooks.`,
      );
    }
    return { target: configured, exists: false };
  }
}

async function readConfigObject(path: string): Promise<{
  data: Record<string, unknown>;
  existed: boolean;
  target: string;
}> {
  const resolved = await resolveConfigFile(path);
  if (!resolved.exists)
    return { data: {}, existed: false, target: resolved.target };
  const raw = await readFile(resolved.target, "utf8");
  if (!raw.trim()) return { data: {}, existed: true, target: resolved.target };
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    throw new Error(
      `${path} is not valid JSON. Fix it before running zack skills install --hooks.`,
    );
  }
  if (!isPlainObject(parsed)) {
    throw new Error(`${path} must contain a JSON object.`);
  }
  return { data: parsed, existed: true, target: resolved.target };
}

async function writeJsonAtomic(path: string, data: Record<string, unknown>) {
  await mkdir(dirname(path), { recursive: true });
  const temp = `${path}.${randomUUID()}.tmp`;
  try {
    await writeFile(temp, `${JSON.stringify(data, null, 2)}\n`, { flag: "wx" });
    await rename(temp, path);
  } finally {
    await rm(temp, { force: true });
  }
}

function findMatchingEntries(
  client: SkillSetClient,
  config: Record<string, unknown>,
  event: string,
): unknown[] {
  const hooks = isPlainObject(config.hooks) ? config.hooks : null;
  const list = hooks && Array.isArray(hooks[event]) ? hooks[event] : [];
  if (client === "cursor") {
    return list.filter(
      (item) => isPlainObject(item) && isZackHookCommand(item.command),
    );
  }
  return list.filter(
    (group) =>
      isPlainObject(group) &&
      Array.isArray(group.hooks) &&
      group.hooks.some(
        (handler) =>
          isPlainObject(handler) && isZackHookCommand(handler.command),
      ),
  );
}

function stripZackEntries(
  client: SkillSetClient,
  config: Record<string, unknown>,
  event: string,
): { next: Record<string, unknown>; removedCount: number } {
  const next: Record<string, unknown> = { ...config };
  if (!isPlainObject(next.hooks)) return { next, removedCount: 0 };
  const hooks: Record<string, unknown> = { ...next.hooks };
  const existing = hooks[event];
  if (!Array.isArray(existing)) return { next, removedCount: 0 };

  let removedCount = 0;
  if (client === "cursor") {
    const kept = existing.filter((item) => {
      if (isPlainObject(item) && isZackHookCommand(item.command)) {
        removedCount += 1;
        return false;
      }
      return true;
    });
    if (kept.length > 0) hooks[event] = kept;
    else delete hooks[event];
  } else {
    const kept: unknown[] = [];
    for (const group of existing) {
      if (!isPlainObject(group) || !Array.isArray(group.hooks)) {
        kept.push(group);
        continue;
      }
      const handlers = group.hooks.filter((handler) => {
        if (isPlainObject(handler) && isZackHookCommand(handler.command)) {
          removedCount += 1;
          return false;
        }
        return true;
      });
      if (handlers.length > 0) {
        kept.push({ ...group, hooks: handlers });
      }
    }
    if (kept.length > 0) hooks[event] = kept;
    else delete hooks[event];
  }

  if (Object.keys(hooks).length > 0) next.hooks = hooks;
  else delete next.hooks;
  return { next, removedCount };
}

export async function planSessionHooks(
  clients: readonly SkillSetClient[] = skillSetClients,
): Promise<HookPlan> {
  const scriptPath = hookScriptPath();
  const entries = await Promise.all(
    clients.map(async (client): Promise<HookPlanEntry> => {
      const configPath = hookConfigPath(client);
      const { event, entry, note } = await entryForClient(client, scriptPath);
      let action: HookPlanEntry["action"] = "add";
      try {
        const { data } = await readConfigObject(configPath);
        const matches = findMatchingEntries(client, data, event);
        if (
          matches.length === 1 &&
          JSON.stringify(matches[0]) === JSON.stringify(entry)
        ) {
          action = "current";
        } else if (matches.length > 0) {
          action = "update";
        }
      } catch {
        // Surface JSON parse errors during apply.
      }
      return { client, configPath, event, action, entry, note };
    }),
  );
  return {
    scriptPath,
    byteBudget: SESSION_HOOK_BYTE_BUDGET,
    entries,
  };
}

export function formatSessionHookPlan(plan: HookPlan): string {
  const lines = [
    `Session-start hook plan (budget: ${plan.byteBudget} bytes, POSIX sh + curl):`,
    `  Script: ${plan.scriptPath}`,
  ];
  for (const item of plan.entries) {
    const verb =
      item.action === "current"
        ? "Already configured in"
        : item.action === "update"
          ? "Will update in"
          : "Will add to";
    lines.push(`  ${item.client}: ${verb} ${item.configPath} (${item.event}):`);
    lines.push(
      JSON.stringify(item.entry, null, 2)
        .split("\n")
        .map((line) => `    ${line}`)
        .join("\n"),
    );
    if (item.note) lines.push(`    Note: ${item.note}`);
  }
  return lines.join("\n");
}

export async function installSessionHooks(
  clients: readonly SkillSetClient[] = skillSetClients,
): Promise<{ scriptPath: string; results: HookApplyResult[] }> {
  const scriptPath = hookScriptPath();
  await mkdir(dirname(scriptPath), { recursive: true, mode: 0o700 });
  const tempScript = `${scriptPath}.${randomUUID()}.tmp`;
  try {
    await writeFile(tempScript, renderSessionStartScript(), {
      flag: "wx",
      mode: 0o755,
    });
    await chmod(tempScript, 0o755);
    await rename(tempScript, scriptPath);
  } finally {
    await rm(tempScript, { force: true });
  }

  const results: HookApplyResult[] = [];
  for (const client of clients) {
    const configPath = hookConfigPath(client);
    try {
      const { event, entry } = await entryForClient(client, scriptPath);
      const { data, target } = await readConfigObject(configPath);
      const existing = findMatchingEntries(client, data, event);
      if (
        existing.length === 1 &&
        JSON.stringify(existing[0]) === JSON.stringify(entry)
      ) {
        results.push({ client, configPath, state: "current", entry });
        continue;
      }
      const { next, removedCount } = stripZackEntries(client, data, event);
      if (client === "cursor" && next.version === undefined) {
        next.version = 1;
      }
      const hooks = isPlainObject(next.hooks) ? { ...next.hooks } : {};
      const list = Array.isArray(hooks[event]) ? [...hooks[event]] : [];
      list.push(entry);
      hooks[event] = list;
      next.hooks = hooks;
      await writeJsonAtomic(target, next);
      results.push({
        client,
        configPath,
        state: removedCount > 0 ? "updated" : "installed",
        entry,
      });
    } catch (error) {
      results.push({
        client,
        configPath,
        state: "failed",
        error: error instanceof Error ? error.message : String(error),
      });
    }
  }
  return { scriptPath, results };
}

export async function uninstallSessionHooks(
  clients: readonly SkillSetClient[] = skillSetClients,
): Promise<{ scriptRemoved: boolean; results: HookApplyResult[] }> {
  const scriptPath = hookScriptPath();
  const results: HookApplyResult[] = [];

  for (const client of clients) {
    const configPath = hookConfigPath(client);
    const event = client === "cursor" ? "sessionStart" : "SessionStart";
    try {
      const { data, existed, target } = await readConfigObject(configPath);
      if (!existed) {
        results.push({ client, configPath, state: "missing" });
        continue;
      }
      const { next, removedCount } = stripZackEntries(client, data, event);
      if (removedCount === 0) {
        results.push({ client, configPath, state: "missing" });
        continue;
      }
      const remainingKeys = Object.keys(next);
      const emptyCursorOnly =
        client === "cursor" &&
        remainingKeys.length === 1 &&
        remainingKeys[0] === "version";
      if (remainingKeys.length === 0 || emptyCursorOnly) {
        await rm(target, { force: true });
      } else {
        await writeJsonAtomic(target, next);
      }
      results.push({ client, configPath, state: "removed" });
    } catch (error) {
      results.push({
        client,
        configPath,
        state: "failed",
        error: error instanceof Error ? error.message : String(error),
      });
    }
  }

  // Remove the shared script once no harness config references it anymore.
  let anyRemaining = false;
  for (const client of skillSetClients) {
    const configPath = hookConfigPath(client);
    const event = client === "cursor" ? "sessionStart" : "SessionStart";
    try {
      const { data, existed } = await readConfigObject(configPath);
      if (existed && findMatchingEntries(client, data, event).length > 0) {
        anyRemaining = true;
        break;
      }
    } catch {
      // Keep script if another config cannot be read safely.
      anyRemaining = true;
      break;
    }
  }

  let scriptRemoved = false;
  if (!anyRemaining) {
    const info = await lstat(scriptPath).catch((err: NodeJS.ErrnoException) =>
      err.code === "ENOENT" ? null : Promise.reject(err),
    );
    if (info?.isFile()) {
      await rm(scriptPath, { force: true });
      scriptRemoved = true;
    }
  }
  return { scriptRemoved, results };
}
