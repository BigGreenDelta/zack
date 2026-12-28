import { createReadStream } from "node:fs";
import { glob, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { join, win32 } from "node:path";
import { createInterface } from "node:readline";

export type Speech = {
  role: "User" | "Assistant" | "Another agent";
  id: string;
  time: string;
  text: string;
  note?: string;
  skip?: boolean;
};

export function logRoots(home = homedir(), paths = { join }) {
  return {
    claude: paths.join(
      process.env.CLAUDE_CONFIG_DIR || paths.join(home, ".claude"),
      "projects",
    ),
    codex: paths.join(
      process.env.CODEX_HOME || paths.join(home, ".codex"),
      "sessions",
    ),
  };
}

type ChatLog = { path: string; session: string; codex: boolean };
const rolloutId = /-([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})\.jsonl$/i;

export async function findLog(session?: string) {
  const roots = logRoots();
  const { CODEX_THREAD_ID, CLAUDE_CODE_SESSION_ID } = process.env;
  // A nested agent can inherit its parent's id even when its own log is missing.
  if (session === undefined && CODEX_THREAD_ID && CLAUDE_CODE_SESSION_ID)
    throw new Error(
      "Both session IDs are set. For --session <id>, use CODEX_THREAD_ID in Codex or CLAUDE_CODE_SESSION_ID in Claude Code.",
    );
  const id = session ?? (CODEX_THREAD_ID || CLAUDE_CODE_SESSION_ID);
  if (!id) throw new Error("No chat session here. Use --session <id>.");
  if (!/^[\w-]+$/.test(id)) throw new Error("Invalid session id.");
  let found: ChatLog | undefined;
  for (const codex of session ? [true, false] : [Boolean(CODEX_THREAD_ID)]) {
    const cwd = codex ? roots.codex : roots.claude;
    const pattern = codex ? `*/*/*/rollout-*-${id}.jsonl` : `*/${id}.jsonl`;
    for await (const name of glob(pattern, { cwd })) {
      const path = join(cwd, name);
      if (!(await stat(path)).isFile()) continue;
      if (found)
        throw new Error(
          "Multiple matching chat logs. Use a unique --session <id>.",
        );
      // An explicit suffix and the full rollout id share a lock and cursor.
      const full = codex ? rolloutId.exec(name)?.[1] : undefined;
      found = { path, session: full ?? id, codex };
    }
  }
  if (!found) throw new Error("No readable log for this chat session.");
  return found;
}

const injected =
  /^(?:<local-command-|<bash-std(?:out|err)>|<task-notification>|<environment_context>|<user_instructions>|<turn_aborted>|<skill>|# AGENTS\.md instructions|Base directory for this skill:|\[Request interrupted by user|Caveat: The messages below were generated)/;
const header =
  /^\[(?:Orca\b|Your SOUL\.md|Your MEMORY\.md|Your memory\/|The skills from your linked|Agent mail\.|Payload\b|To give this worker|This worker was started|Its follow-up|This answers your request|Reply:)/m;

// Keep ambiguous blocks intact instead of dropping someone's own words.
function withoutContext(text: string) {
  while (text.search(header) === 0) {
    let depth = 0;
    let end = 0;
    for (const match of text.matchAll(/[[\]]/g)) {
      depth += match[0] === "[" ? 1 : -1;
      if (
        depth <= 0 &&
        (!text[match.index + 1] || text[match.index + 1] === "\n")
      ) {
        end = match.index + 1;
        break;
      }
    }
    if (!end) break;
    let rest = text.slice(end);
    if (/^\[(?:Orca rules update|Your SOUL\.md|The skills from)/.test(text)) {
      const next = rest.search(header);
      if (next < 0) break;
      rest = rest.slice(next);
    } else {
      rest = rest.replace(/^\s*Changed: memory\/[^\n]*/, "");
      const data =
        /^\s*(?:(?:Added|Removed|Changed):[^\n]*\n)*<<<\n.*?\n>>>[ \t]*(?=\n|$)/s;
      while (data.test(rest)) rest = rest.replace(data, "");
    }
    text = rest.trim();
  }
  return text;
}

const saving =
  /^(?:(?:ok|okay|now|first|i'll|i will|let me|i'm|i am)[,.]? )*(?:sav(?:e|ing)|сохраняю)(?: (?:the|this|whole|current|full|chat|session|conversation|to|in|zack|now|it|чат))*[.!:… ]*$/i;
const page = String.raw`https?://[^\s<>()\[\]]+/[0-9a-f-]{36}(?![\w/?#-])`;
const label = "Saved(?:, urgent)?(?: already(?:, nothing new since)?)?";
const confirmation = new RegExp(
  "^[*_`]*(?:" +
    label +
    "[*_`]*:[*_`]*\\s+[*_`]*" +
    String.raw`(?:\[[^\]\n]*\]\(<?${page}>?\)|<?${page}>?)` +
    "|\\[[*_`]*" +
    label +
    "[*_`]*(?::\\s+" +
    page +
    ")?[*_`]*\\]\\(<?" +
    page +
    ">?\\)" +
    "|" +
    label +
    "\\.?[*_`]*\\s+Source:?\\s+[*_`]*[0-9a-f-]{36}[*_`]*(?: \\(\\d[^()\\n]* s\\))?" +
    "|(?:Not )?saved(?=[.*_`\\s]*$))[*_`]*\\.?\\s*",
  "i",
);

type Block = {
  type?: string;
  text?: string;
  input?: unknown;
  content?: unknown;
};
function blocks(content: unknown): Block[] {
  if (typeof content === "string") return [{ type: "text", text: content }];
  return Array.isArray(content)
    ? content.filter((b) => b && typeof b === "object")
    : [];
}

function words(content: unknown) {
  return blocks(content).flatMap((b) =>
    typeof b.text === "string" &&
    ["text", "input_text", "output_text"].includes(b.type ?? "")
      ? [b.text]
      : [],
  );
}

export async function readChat(log?: ChatLog | string) {
  const { path, session, codex } =
    typeof log === "object" ? log : await findLog(log);
  const messages: Speech[] = [];
  const seen = new Set<string>();
  let title = "",
    folder = "",
    mail = 0;
  let printed: string[] | undefined;
  function announcement() {
    const last = messages.at(-1);
    if (last?.role === "Assistant" && saving.test(last.text)) last.skip = true;
  }
  function tool(input: unknown) {
    const call = JSON.stringify(input ?? "");
    if (
      /(?:fast_save\.py|\bzack(?:\.exe)?(?:\s+--profile(?:=|\s+)\S+)?\s+save\b)/i.test(
        call,
      ) &&
      !call.includes("--dry-run")
    ) {
      printed = [];
      announcement();
    }
  }
  function result(content: unknown) {
    if (!printed) return;
    const output = words(content).join("\n").replaceAll("\\n", "\n");
    printed.push(
      ...(output.match(/^(?:NOT SAVED|Not remembered): .+$/gm) ?? []),
    );
  }
  function user(content: unknown, time: string, id: string) {
    let role: Speech["role"] = "User";
    const parts = [];
    for (const raw of words(content)) {
      let text = raw
        .replace(/<system-reminder>.*?<\/system-reminder>\s*/gs, "")
        .trim();
      if (text.startsWith("Zack chat save request.\n"))
        text = text.replace(/^.*?\n(?=\/save(?:-asap)?(?:\s|$))/s, "");
      const command = /<command-name>\/?([^<\s]+)<\/command-name>/.exec(text);
      if (command) {
        const args = /<command-args>(.*?)<\/command-args>/s.exec(text)?.[1];
        text = `/${command[1]} ${args ?? ""}`.trim();
      } else if (
        text.startsWith("You are working inside Orca, a multi-agent IDE.")
      ) {
        role = "Another agent";
        text =
          text.split("=== TASK ===").slice(1).join("=== TASK ===").trim() ||
          text;
      } else {
        if (text.startsWith("[Orca sent this automation"))
          role = "Another agent";
        text = withoutContext(
          text
            .replace(
              /^─{4} From: .*?(?:^─{20,}[ \t]*$|(?=^\[Agent mail\.))/gms,
              () => {
                mail++;
                return "";
              },
            )
            .trim(),
        );
      }
      if (text && !injected.test(text)) parts.push(text);
    }
    if (!parts.length) return;
    printed = undefined;
    const text = parts.join("\n\n");
    const own =
      /^\[?[/$](?:[\w-]+:)*(?:mcp__[\w.-]+__)?(?:save-asap|fast-save|save)(?![\w-])(?:\]\([^)\n]*\))?/.exec(
        text,
      );
    messages.push({
      role,
      text,
      time,
      id,
      note: own ? text.slice(own[0].length).trim() : undefined,
    });
  }
  function assistant(raw: string, time: string, id: string) {
    let text = raw.trim();
    if (printed) {
      text = text.replace(confirmation, "");
      for (const line of printed) {
        const plain = text.replace(/^[*_`]+/, "");
        if (plain.startsWith(line))
          text = plain.slice(line.length).replace(/^[*_`\s]+/, "");
      }
    }
    if (text) messages.push({ role: "Assistant", text, time, id });
  }

  // Stream the log. Codex's fallback ids count all lines, including non-message records.
  const input = createReadStream(path);
  const lines = createInterface({ input, crlfDelay: Infinity });
  let number = -1;
  try {
    for await (const line of lines) {
      number++;
      if (
        !(
          codex
            ? /"response_item"|"session_meta"/
            : /"user"|"assistant"|"queued_command"|-title/
        ).test(line)
      )
        continue;
      let row: ReturnType<typeof JSON.parse>;
      try {
        row = JSON.parse(line);
      } catch {
        continue;
      }
      const item = codex ? row?.payload : row;
      if (!item || row.isSidechain) continue;
      const time = typeof row.timestamp === "string" ? row.timestamp : "";
      const key = String((codex ? item.id : row.uuid) || `line-${number}`);
      if (codex && row.type === "session_meta") {
        if (typeof item.cwd === "string") folder ||= win32.basename(item.cwd);
        continue;
      }
      if (codex && row.type !== "response_item") continue;
      if (!codex && ["custom-title", "ai-title"].includes(row.type)) {
        const name = row.customTitle || row.aiTitle;
        if (typeof name === "string" && !/^@\d{1,2}:\d{2}\b/.test(name))
          title = name;
        continue;
      }
      if (
        codex &&
        ["function_call", "custom_tool_call", "local_shell_call"].includes(
          item.type,
        )
      ) {
        tool([item.arguments, item.input, item.action]);
        continue;
      }
      if (
        codex &&
        ["function_call_output", "custom_tool_call_output"].includes(item.type)
      ) {
        result(item.output);
        continue;
      }
      if (
        codex
          ? item.type !== "message"
          : !["user", "assistant", "attachment"].includes(row.type)
      )
        continue;
      if (seen.has(key)) continue;
      seen.add(key);
      if (!codex && typeof row.cwd === "string")
        folder ||= win32.basename(row.cwd);
      const role = codex ? item.role : row.type;
      const content = codex ? item.content : row.message?.content;
      if (role === "attachment") {
        const q = row.attachment;
        if (
          q?.type === "queued_command" &&
          q.commandMode === "prompt" &&
          (!q.origin?.kind || q.origin.kind === "human")
        )
          user(q.prompt, q.timestamp || time, key);
      } else if (role === "assistant" && !row.isApiErrorMessage) {
        if (codex) assistant(words(content).join("\n\n"), time, key);
        else
          for (const b of blocks(content)) {
            if (b.type === "text" && typeof b.text === "string")
              assistant(b.text, time, key);
            if (b.type === "tool_use") tool(b.input);
          }
      } else if (role === "user") {
        const answers = row.toolUseResult?.answers;
        if (answers && typeof answers === "object") {
          const text = Object.entries(answers)
            .map(([q, a]) => `${q}\nAnswer: ${a}`)
            .join("\n\n");
          if (text) messages.push({ role: "User", text, time, id: key });
        } else if (
          !row.isMeta &&
          !row.isCompactSummary &&
          !row.isVisibleInTranscriptOnly &&
          (!row.origin?.kind || row.origin.kind === "human")
        ) {
          for (const b of blocks(content))
            if (b.type === "tool_result") result(b.content);
          user(content, time, key);
        }
      }
    }
  } finally {
    input.destroy();
  }
  announcement();
  if (!title)
    title =
      messages
        .find((m) => m.role === "User" && m.note === undefined)
        ?.text.split("\n", 1)[0] ?? "";
  return {
    session,
    app: codex ? "Codex" : "Claude Code",
    title,
    folder,
    messages,
    mail,
  };
}
