import { stat } from "node:fs/promises";
import { open } from "./home-fs.ts";
/** Cursor writes one JSON object per line. Ignore tool calls and answers. */
export async function transcript(path: string | undefined, offset: number) {
  const prompts: string[] = [];
  if (!path || !(await stat(path).catch(() => null))?.isFile())
    return { offset, prompts };
  const file = await open(path, "r");
  try {
    const { size } = await file.stat();
    const position = Math.max(
      size - 2 * 1024 * 1024,
      offset <= size ? offset : 0,
    );
    const bytes = Buffer.alloc(size - position);
    const { bytesRead } = await file.read(bytes, 0, bytes.length, position);
    const lines = bytes.subarray(0, bytesRead).toString("utf8").split("\n");
    const trailing = lines.pop() ?? "";
    for (const line of lines) {
      try {
        const row = JSON.parse(line);
        const message = row.message ?? row.payload ?? row;
        if ((message.role ?? row.role ?? row.type) !== "user") continue;
        if (typeof message.content === "string") prompts.push(message.content);
        else if (Array.isArray(message.content))
          for (const part of message.content)
            if (
              ["text", "input_text"].includes(part.type) &&
              typeof part.text === "string"
            )
              prompts.push(part.text);
      } catch {
        // An incomplete or malformed record cannot warrant a reminder.
      }
    }
    return {
      offset: position + bytesRead - Buffer.byteLength(trailing),
      prompts,
    };
  } finally {
    await file.close();
  }
}

const metaScan = 1024 * 1024;
/**
 * Where a Codex session runs, from its transcript's first line
 * (`session_meta`): "exec" for `codex exec`, whose last message is the
 * run's output. The transcript format is not a stable interface, so an
 * unreadable first line counts as unknown.
 */
export async function transcriptSource(path: string | undefined) {
  if (!path || !(await stat(path).catch(() => null))?.isFile()) return;
  const file = await open(path, "r");
  try {
    const bytes = Buffer.alloc(metaScan);
    const { bytesRead } = await file.read(bytes, 0, metaScan, 0);
    const text = bytes.subarray(0, bytesRead).toString("utf8");
    const end = text.indexOf("\n");
    if (end < 0) return;
    const row = JSON.parse(text.slice(0, end)) as {
      type?: string;
      payload?: { source?: unknown };
    };
    const source = row.type === "session_meta" ? row.payload?.source : null;
    return typeof source === "string" ? source : undefined;
  } catch {
    return;
  } finally {
    await file.close();
  }
}
