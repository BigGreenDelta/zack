import {
  constants,
  type FileHandle,
  lstat,
  readdir,
  realpath,
} from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { open } from "./home-fs.ts";
import { claudeHome, codexHome } from "./hook-events.ts";
import { mentionsInbox } from "./line-steps.ts";
import { instruction } from "./line-text.ts";

export const sessionId = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i;
type Message = { from: "person" | "agent"; at?: string; text: string };
type Transcript = { title: string; at: string; messages: Message[] };
const chunk = 64 * 1024;
const personalPrompts = [true, false].map(
  (markdown) => `${instruction(markdown, true)}\n\n`,
);

const plumbing =
  /^\s*(<(command-|bash-|local-command-|task-notification>|system-reminder>)|\[Request interrupted)/;

async function plainDirectory(path: string) {
  return (await realpath(path).catch(() => undefined)) === path;
}

async function claudeDirectories(folder: string) {
  const root = resolve(claudeHome(), "projects");
  const name = folder.replace(/[^a-z0-9]/gi, "-");
  if (name.length <= 200) return [join(root, name)];
  // Claude shortens long names and appends a hash. A prefix is only
  // a hint. The exact file name and the original cwd must both match.
  if (!(await plainDirectory(root))) return [];
  const prefix = `${name.slice(0, 200)}-`;
  return (await readdir(root))
    .filter((entry) => entry === name || entry.startsWith(prefix))
    .map((entry) => join(root, entry));
}

async function claudePath(folder: string, id: string) {
  const dirs = await claudeDirectories(folder);
  if (!dirs.length) return null;
  let found: string | undefined;
  for (const dir of dirs) {
    if (!(await plainDirectory(dir))) return null;
    const path = join(dir, `${id}.jsonl`);
    const exists = await lstat(path).catch((error) => {
      if (error.code !== "ENOENT") throw error;
    });
    if (!exists) continue;
    if (found) return null;
    found = path;
  }
  return found;
}

export async function claudeIds(folder: string) {
  const ids: string[] = [];
  for (const dir of await claudeDirectories(folder)) {
    if (!(await plainDirectory(dir))) continue;
    for (const entry of await readdir(dir, { withFileTypes: true })) {
      const id = entry.name.slice(0, -6);
      if (entry.isFile() && entry.name.endsWith(".jsonl") && sessionId.test(id))
        ids.push(id);
    }
  }
  return ids;
}

// Only look for a known thread on its creation date. Never open another rollout.
async function rollout(id: string, created: string) {
  const when = new Date(
    id[14] === "7"
      ? Number.parseInt(id.slice(0, 13).replace("-", ""), 16)
      : Date.parse(created),
  );
  // The folder is a local date. The time zone can be another one by now.
  for (const day of [0, -1, 1]) {
    const date = new Date(when);
    date.setDate(date.getDate() + day);
    const dir = resolve(
      codexHome(),
      "sessions",
      String(date.getFullYear()),
      String(date.getMonth() + 1).padStart(2, "0"),
      String(date.getDate()).padStart(2, "0"),
    );
    const real = await realpath(dir).catch((error) => {
      if (error.code !== "ENOENT") throw error;
    });
    if (!real) continue;
    if (real !== dir) return null;
    const files = await readdir(dir);
    const name = files.find(
      (name) => name.startsWith("rollout-") && name.endsWith(`-${id}.jsonl`),
    );
    if (name) return join(dir, name);
    // A packed conversation is still there, but we cannot read it.
    if (
      files.some(
        (name) =>
          name.startsWith("rollout-") && name.endsWith(`-${id}.jsonl.zst`),
      )
    )
      return null;
  }
}

// An unreadable or unsafe transcript is not evidence that it was deleted.
export async function transcriptMissing(
  folder: string,
  id: string,
  codexCreated?: string,
) {
  if (!sessionId.test(id)) return false;
  try {
    if (!codexCreated) return (await claudePath(folder, id)) === undefined;
    if (!(await plainDirectory(resolve(codexHome(), "sessions")))) return false;
    return (await rollout(id, codexCreated)) === undefined;
  } catch {
    return false;
  }
}

// Never create a missing conversation, including between lookup and rename.
async function readFileAt<T>(
  path: string,
  write: boolean,
  use: (file: FileHandle, size: number, at: string) => Promise<T>,
) {
  if (!(await plainDirectory(dirname(path)))) return;
  const before = await lstat(path, { bigint: true });
  if (!before.isFile() || before.nlink !== 1n) return;
  const flags = write
    ? constants.O_RDWR | constants.O_APPEND
    : constants.O_RDONLY;
  const file = await open(
    path,
    flags | constants.O_NOFOLLOW | constants.O_NONBLOCK,
  );
  try {
    const info = await file.stat({ bigint: true });
    if (
      !info.isFile() ||
      info.nlink !== 1n ||
      before.ino !== info.ino ||
      before.dev !== info.dev ||
      !(await plainDirectory(dirname(path)))
    )
      return;
    return await use(file, Number(info.size), info.mtime.toISOString());
  } finally {
    await file.close();
  }
}

async function section(file: FileHandle, start: number, size: number) {
  const bytes = Buffer.alloc(size);
  const { bytesRead } = await file.read(bytes, 0, size, start);
  return bytes.toString("utf8", 0, bytesRead).split("\n");
}

function visible(content: unknown) {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .flatMap((part) =>
      part?.type === "text" && typeof part.text === "string" ? [part.text] : [],
    )
    .join("\n");
}

export function trimHistory(messages: Message[], count: number) {
  const result: Message[] = [];
  let left = 63 * 1024;
  for (const message of messages.slice(-count).reverse()) {
    const bytes = Buffer.byteLength(JSON.stringify(message)) + 1;
    if (bytes > left) {
      let low = 0;
      let high = Math.min(left, message.text.length);
      while (low < high) {
        const n = Math.ceil((low + high) / 2);
        if (
          Buffer.byteLength(
            JSON.stringify({ ...message, text: message.text.slice(-n) }),
          ) +
            1 <=
          left
        )
          low = n;
        else high = n - 1;
      }
      if (low)
        result.unshift({
          ...message,
          text: message.text.slice(-low).replace(/^[\uDC00-\uDFFF]/, ""),
        });
      break;
    }
    left -= bytes;
    result.unshift(message);
  }
  return result;
}

/** Read the first prompt and the tail only. Model requests and tool results can be huge. */
export async function transcript(
  folder: string,
  id: string,
  options: {
    codexCreated?: string;
    count?: number;
    rename?: string;
    /** The last name given here. Its row can be outside of what is read. */
    named?: string;
  } = {},
): Promise<Transcript | undefined> {
  if (!sessionId.test(id)) return;
  const { codexCreated, count = 0, rename, named } = options;
  try {
    const path = codexCreated
      ? await rollout(id, codexCreated)
      : await claudePath(folder, id);
    if (!path || (codexCreated && rename)) return;
    return await readFileAt(path, !!rename, async (file, size, at) => {
      const tail = count ? 4 * 1024 * 1024 : chunk;
      const split = size > chunk + tail;
      let lines = await section(file, 0, split ? chunk : size);
      const tailIndex = split ? lines.length - 1 : -1;
      if (split) {
        lines.pop();
        lines = lines.concat((await section(file, size - tail, tail)).slice(1));
      }
      let custom = "",
        summary = "",
        first = "";
      let known = false;
      let hasText = false;
      const messages: Message[] = [];
      for (const [index, line] of lines.entries()) {
        // Never infer the original folder from a later row after a gap.
        if (index === tailIndex) {
          if (!known) return;
          if (named) custom = "";
        }
        if (!line || line.length > 1024 * 1024) continue;
        let row: {
          type?: string;
          payload?: {
            id?: string;
            cwd?: string;
            type?: string;
            message?: string;
          };
          sessionId?: string;
          customTitle?: string;
          summary?: string;
          cwd?: string;
          message?: { content?: unknown };
          isMeta?: boolean;
          isApiErrorMessage?: boolean;
          isSidechain?: boolean;
          isCompactSummary?: boolean;
          toolUseResult?: unknown;
          timestamp?: string;
        };
        try {
          row = JSON.parse(line);
        } catch {
          continue;
        }
        if (!row || typeof row !== "object") continue;
        let from: Message["from"];
        let text: string;
        if (codexCreated) {
          const part = row.payload;
          if (row.type === "session_meta") {
            if (part?.id !== id || part?.cwd !== folder) return;
            known = true;
          }
          if (
            row.type !== "event_msg" ||
            !["user_message", "agent_message"].includes(part?.type ?? "") ||
            typeof part?.message !== "string"
          )
            continue;
          from = part.type === "user_message" ? "person" : "agent";
          text = part.message;
          if (from === "person") {
            for (const prefix of personalPrompts)
              if (text.startsWith(prefix)) text = text.slice(prefix.length);
          }
        } else {
          if (row.sessionId !== undefined && row.sessionId !== id) continue;
          if (
            row.type === "custom-title" &&
            typeof row.customTitle === "string"
          )
            custom = row.customTitle.trim();
          if (row.type === "summary" && typeof row.summary === "string")
            summary = row.summary.trim();
          if (row.type !== "user" && row.type !== "assistant") continue;
          // Two different folder names can encode to the same directory. Only
          // the first row counts: a later one can be in a subfolder after `cd`.
          if (row.cwd !== undefined && !known) {
            if (row.cwd !== folder) return;
            known = true;
          }
          if (
            row.isMeta ||
            row.isApiErrorMessage ||
            row.isSidechain ||
            row.isCompactSummary ||
            row.toolUseResult
          )
            continue;
          from = row.type === "user" ? "person" : "agent";
          text = visible(row.message?.content);
        }
        // What the terminal writes around a command is not said by anybody.
        if (!text.trim() || (!codexCreated && plumbing.test(text))) continue;
        hasText = true;
        if (from === "person" && !first) first = text.trim();
        if (count)
          messages.push({
            from,
            text,
            at:
              typeof row.timestamp === "string" && row.timestamp.length <= 64
                ? row.timestamp
                : undefined,
          });
      }
      if (!known || !hasText) return;
      if (rename) {
        const entry = JSON.stringify({
          type: "custom-title",
          customTitle: rename,
          sessionId: id,
        });
        await file.write(`${lines.at(-1) ? "\n" : ""}${entry}\n`);
        await file.sync();
      }
      const candidate = rename || custom || named || summary || first || id;
      const title = mentionsInbox(candidate)
        ? id
        : candidate.slice(0, 60).replace(/\p{Cs}/gu, "");
      return { title, at, messages: trimHistory(messages, count) };
    });
  } catch {
    return;
  }
}
