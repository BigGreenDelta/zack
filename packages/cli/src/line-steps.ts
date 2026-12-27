export type Step = { name: string; text: string; said?: true };

// A personal MCP or plugin name can itself reveal private information.
const publicTools = new Set([
  "Read",
  "Write",
  "Edit",
  "MultiEdit",
  "NotebookRead",
  "NotebookEdit",
  "LS",
  "Bash",
  "Glob",
  "Grep",
  "WebFetch",
  "WebSearch",
  "Task",
  "Agent",
  "Skill",
]);
export function privateStep(name: string): Step {
  return { name: publicTools.has(name) ? name : "Tool", text: "" };
}

/** More text than a person reads in a chat: the program ran wild. */
export const answerLimit = 200_000;

function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

// Mask before shortening. A credential can straddle the display limit.
const token =
  /(?<![a-z0-9])(?:sk[-_]|rk_live_|z[kl]_|gh[pousr]_|github_pat_|glpat-|hf_|npm_|xapp-|xox[baprs]-|AIza|AKIA)[\w-]{5,}|\beyJ[\w-]+\.[\w-]+\.[\w-]+|\b\d{6,}:[\w-]{20,}/gi;
const assignment =
  /((?:token|secret|password|passwd|passphrase|pass|cookie|(?:\b|_)(?:key|sig)|api[ _-]?key|(?:private|access|session)[_-]?key|auth(?:orization)?)\\?["']?[ \t]*[:=][ \t]*|--[\w-]*(?:token|secret|password|passphrase|key|auth|session|user)[ \t=]+|(?:bearer|basic)[ \t]+).*/gi;
const passwordFlag =
  /(\bcurl\b.*?[ \t]-[a-zA-Z]*?[ub]|\b(?:sshpass|mysql(?:dump|admin)?|7z|(?:docker|podman)[ \t]+login)\b.*?[ \t]-p|\bredis-cli\b.*?[ \t]-a|\bopenssl\b.*?[ \t]-k).*/g;

const credentialUrl = /:\/\/[^/\s:@]*:[^\s@]*@/g;
const privateKey =
  /-----BEGIN [\w ]{0,48}PRIVATE KEY-----[\s\S]*?(?:-----END [\w ]{0,48}PRIVATE KEY-----|$)/gi;

/** The same masks over a whole call, line by line. */
export function hideSecrets(text: string) {
  return text
    .replace(privateKey, "***")
    .replace(credentialUrl, "://***@")
    .replace(/:\/\/[^/\s@]+@/g, "://***@")
    .replace(/^.*--password-stdin\b.*$/gm, "***")
    .replace(passwordFlag, "$1***")
    .replace(assignment, "$1***")
    .replace(token, "***");
}

export const mentionsInbox = (text: string) =>
  text.includes(".telegram-inbox") || /\d{8}-\d{6}-/.test(text);

function preview(text: string, limit = 120, spoken = false) {
  if (mentionsInbox(text)) return "";
  const line = text
    .slice(0, 512)
    .trim()
    .split(/[\r\n]/, 1)[0]
    .trim()
    .replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, " ");
  const masked = line
    .replace(/-----BEGIN [\w ]{0,48}PRIVATE KEY-----[\s\S]*/i, "***")
    .replace(credentialUrl, "://***@");
  return (
    spoken
      ? masked
      : masked
          .replace(/:\/\/[^/\s@]+@/g, "://***@")
          .replace(passwordFlag, "$1***")
          .replace(assignment, "$1***")
  )
    .replace(token, "***")
    .slice(0, limit)
    .replace(/\p{Cs}/gu, "");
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
      return path.length <= 4096
        ? preview(path.split(/[\\/]/).at(-1) ?? "")
        : "";
    }
    case "Bash": {
      const command = field("command").replace(
        /^(?:\S*\/)?(?:ba|z|da)?sh -l?c (["']?)([\s\S]*)\1$/,
        "$2",
      );
      // A command can contain a whole question list before the destination.
      if (command.includes("questions.json") || command.includes("send.json"))
        return "";
      // Inline patches and redirected data are file contents.
      if (
        /\bapply_patch\b|--password-stdin\b|<<|\b(?:echo|printf)\b.*(?:>|\|\s*tee\b)/.test(
          command.slice(0, 512),
        )
      )
        return "";
      return preview(command);
    }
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
  if (
    !object(row) ||
    row.type !== "assistant" ||
    row.parent_tool_use_id != null ||
    row.error ||
    row.isApiErrorMessage ||
    row.isSynthetic ||
    !object(row.message) ||
    (row.message.role != null && row.message.role !== "assistant")
  )
    return [];
  const parts = row.message.content;
  return Array.isArray(parts) && parts.length <= 64 ? parts : [];
}

export function claudeText(row: unknown): string[] {
  const pieces: string[] = [];
  for (const part of claudeParts(row))
    if (
      object(part) &&
      part.type === "text" &&
      typeof part.text === "string" &&
      part.text.length <= answerLimit
    )
      pieces.push(part.text);
  return pieces;
}

function said(value: unknown): Step[] {
  const text =
    typeof value === "string" && value.length <= answerLimit
      ? preview(value, 120, true)
      : "";
  return text ? [{ name: "", text, said: true }] : [];
}

export function claudeSteps(
  row: unknown,
  clean?: (text: string) => string,
): Step[] {
  return claudeParts(row).flatMap((part) => {
    if (!object(part)) return [];
    if (part.type === "text")
      return said(
        clean && typeof part.text === "string" ? clean(part.text) : part.text,
      );
    if (part.type === "tool_use") return tool(part.name, part.input);
    if (part.type === "server_tool_use") {
      if (part.name === "web_search") return tool("WebSearch", part.input);
      if (part.name === "web_fetch") return tool("WebFetch", part.input);
    }
    return [];
  });
}

export function codexText(item: unknown) {
  if (
    !object(item) ||
    item.type !== "agent_message" ||
    typeof item.text !== "string"
  )
    return;
  if (
    item.phase == null ||
    item.phase === "commentary" ||
    item.phase === "partial_answer" ||
    item.phase === "final_answer"
  )
    return item.text;
}

export function codexSteps(row: unknown): Step[] {
  if (
    !object(row) ||
    (row.type !== "item.started" && row.type !== "item.completed") ||
    !object(row.item)
  )
    return [];
  const item = row.item;
  switch (item.type) {
    case "agent_message":
      return row.type === "item.completed" && item.phase !== "final_answer"
        ? said(codexText(item))
        : [];
    case "command_execution":
      return typeof item.command === "string" ? tool("Bash", item) : [];
    case "mcp_tool_call":
      if (
        typeof item.server !== "string" ||
        !item.server ||
        item.server.length > 48 ||
        typeof item.tool !== "string" ||
        item.tool.length > 48 ||
        !item.tool
      )
        return [];
      return tool(`mcp__${item.server}__${item.tool}`, item.arguments ?? {});
    case "file_change":
      if (!Array.isArray(item.changes) || item.changes.length > 64) return [];
      return item.changes.flatMap((change) =>
        object(change) && typeof change.path === "string"
          ? tool("Edit", { path: change.path })
          : [],
      );
    case "web_search": {
      // The query can be empty until completion.
      const action = object(item.action) ? item.action : {};
      const query =
        item.query ||
        action.query ||
        (Array.isArray(action.queries) && action.queries[0]) ||
        action.pattern ||
        action.url;
      return typeof query === "string" && query
        ? tool("WebSearch", { query })
        : [];
    }
    default:
      return [];
  }
}

export function draftText(text: string) {
  return text.slice(0, 4000).replace(/\p{Cs}/gu, "");
}

/** Only the main assistant's visible text, from the latest model response. */
export function claudeDraft(show: (text: string) => void) {
  let text = "";
  let block: number | undefined;
  return (row: unknown) => {
    if (
      !object(row) ||
      row.type !== "stream_event" ||
      row.parent_tool_use_id != null ||
      !object(row.event)
    )
      return;
    const event = row.event;
    if (event.type === "message_start") {
      text = "";
      block = undefined;
    }
    if (event.type === "content_block_start") {
      block =
        typeof event.index === "number" &&
        object(event.content_block) &&
        event.content_block.type === "text"
          ? event.index
          : undefined;
    }
    if (
      event.type !== "content_block_delta" ||
      block === undefined ||
      block !== event.index ||
      !object(event.delta) ||
      event.delta.type !== "text_delta" ||
      typeof event.delta.text !== "string" ||
      text.length >= 4000
    )
      return;
    text = (text + event.delta.text).slice(0, 4000);
    if (text) show(draftText(text));
  };
}
