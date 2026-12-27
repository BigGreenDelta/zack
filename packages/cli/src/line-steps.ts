export type Step = { name: string; text: string; said?: true };

function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

// Mask before shortening. A credential can straddle the display limit.
const token =
  /(?:sk[-_]|rk_live_|z[kl]_|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA)[\w-]{8,}|\b\d{6,}:[\w-]{20,}/gi;
const assignment =
  /((?:token|secret|password|passwd|api[ _-]?key|private[_-]?key|access[_-]?key|auth(?:orization)?)["']?\s*[:=]\s*|--(?:token|secret|password|api-?key|auth)\s+|(?:bearer|basic)\s+).*/i;

function preview(text: string, limit = 120) {
  const line = text
    .slice(0, 512)
    .trim()
    .split(/[\r\n]/, 1)[0]
    .trim()
    .replace(/[\p{Cc}\p{Cf}]/gu, " ")
    .replace(/-----BEGIN .*PRIVATE KEY-----.*/i, "***")
    .replace(/:\/\/[^/\s@]+@/g, "://***@")
    .replace(assignment, "$1***")
    .replace(token, "***");
  return line.slice(0, limit).replace(/\p{Cs}/gu, "");
}

function summary(name: string, input: Record<string, unknown>) {
  const field = (key: string) => {
    const value = input[key];
    return typeof value === "string" ? value : "";
  };
  switch (name) {
    case "Read":
    case "Write":
    case "Edit":
    case "MultiEdit":
    case "NotebookRead":
    case "NotebookEdit":
    case "LS": {
      const path =
        field("file_path") || field("path") || field("notebook_path");
      return preview(path.slice(-512).split(/[\\/]/).at(-1) ?? "");
    }
    case "Bash":
      return preview(field("command"));
    case "Glob":
    case "Grep":
      return preview(field("pattern"), 60);
    case "WebFetch":
    case "WebSearch":
      return preview(field("url") || field("query"), 60);
    case "Task":
    case "Agent":
      return preview(field("description"), 60);
    default:
      // Arbitrary arguments can be a file, a patch or a whole message.
      return preview(field("query") || field("url") || field("pattern"), 60);
  }
}

function tool(name: unknown, input: unknown): Step[] {
  if (
    typeof name !== "string" ||
    !/^[\w.-]{1,48}$/.test(name) ||
    preview(name) !== name ||
    !object(input)
  )
    return [];
  return [{ name, text: summary(name, input) }];
}

function claudeParts(row: unknown): unknown[] {
  if (!object(row) || row.type !== "assistant" || !object(row.message))
    return [];
  const parts = row.message.content;
  return Array.isArray(parts) ? parts : [];
}

export function claudeText(row: unknown): string[] {
  const pieces: string[] = [];
  for (const part of claudeParts(row))
    if (object(part) && part.type === "text" && typeof part.text === "string")
      pieces.push(part.text);
  return pieces;
}

function said(value: unknown): Step[] {
  const text = typeof value === "string" ? preview(value) : "";
  return text ? [{ name: "", text, said: true }] : [];
}

export function claudeSteps(row: unknown): Step[] {
  return claudeParts(row).flatMap((part) => {
    if (!object(part)) return [];
    if (part.type === "text") return said(part.text);
    if (part.type === "tool_use") return tool(part.name, part.input);
    return [];
  });
}

export function codexSteps(row: unknown): Step[] {
  if (!object(row) || !object(row.item)) return [];
  const item = row.item;
  if (row.type === "item.started") {
    if (item.type === "command_execution") return tool("Bash", item);
    if (
      item.type === "mcp_tool_call" &&
      typeof item.server === "string" &&
      typeof item.tool === "string"
    )
      return tool(`mcp__${item.server}__${item.tool}`, item.arguments);
  }
  if (row.type === "item.completed") {
    if (item.type === "agent_message") return said(item.text);
    if (item.type === "web_search") return tool("WebSearch", item);
    if (item.type === "file_change" && Array.isArray(item.changes))
      return item.changes.flatMap((change) => tool("Edit", change));
  }
  return [];
}
