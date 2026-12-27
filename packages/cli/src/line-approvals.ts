import { readlinkSync, realpathSync } from "node:fs";
import { homedir } from "node:os";
import {
  basename,
  dirname,
  isAbsolute,
  join,
  relative,
  resolve,
  sep,
} from "node:path";
import { approvalText, type LineApproval } from "@zack/core/line-approval";
import { hideSecrets } from "./line-steps.ts";

type Input = Record<string, unknown>;
export type ToolCall = { tool: string; input: Input; signal: AbortSignal };
/** Only "allow" runs the call. The others say why it did not run. */
export type Verdict = "allow" | "deny" | "timeout" | "gone";
export type AskPermission = (call: ToolCall) => Promise<Verdict>;
type Card = Pick<LineApproval, "tool" | "text" | "partial" | "outside">;

const files = new Set([
  "Read",
  "Write",
  "Edit",
  "MultiEdit",
  "NotebookEdit",
  "LS",
]);

/** Where a path really leads, also if its end is not there yet. */
function followed(path: string, hops = 0): string {
  try {
    return realpathSync(path);
  } catch {
    const above = dirname(path);
    if (above === path || hops > 40) return path;
    const here = join(followed(above, hops), basename(path));
    try {
      return followed(resolve(dirname(here), readlinkSync(here)), hops + 1);
    } catch {
      return here;
    }
  }
}

/** What the person sees of a call. None if its name cannot be shown. */
export function approvalCard(
  tool: string,
  input: Input,
  folder: string,
): Card | undefined {
  if (!/^[\w.:-]{1,128}$/.test(tool) || hideSecrets(tool) !== tool) return;
  const seen = { outside: false, cut: false };
  const field = (key: string) => {
    const value = input[key];
    return typeof value === "string" ? value : "";
  };
  const place = (path: string) => {
    const real = followed(resolve(folder, path));
    const rel = relative(followed(folder), real);
    seen.outside =
      rel === ".." || rel.startsWith(`..${sep}`) || isAbsolute(rel);
    return seen.outside
      ? `\u2026/${real.split(/[\\/]/).filter(Boolean).slice(-2).join("/")}`
      : rel || ".";
  };
  let text: string;
  const path =
    files.has(tool) &&
    (field("file_path") || field("notebook_path") || field("path"));
  if (path) text = place(path);
  else if (tool === "Bash")
    text = [
      // Claude's own words about the command stay out: only the call counts.
      ...(input.dangerouslyDisableSandbox === true
        ? ["dangerouslyDisableSandbox: true"]
        : []),
      field("command"),
    ].join("\n");
  else if (tool === "WebFetch") text = field("url");
  else if (tool === "WebSearch") text = field("query");
  else
    text = Object.entries(input)
      .map(([key, value]) => {
        const line =
          `${key}: ${typeof value === "string" ? value : JSON.stringify(value)}`
            .slice(0, 4000)
            .replace(/\s*[\r\n]\s*/g, " \u21b5 ");
        // A long value must not push the others out of sight.
        const short = hideSecrets(line).slice(0, 300);
        if (short !== line) seen.cut = true;
        return short;
      })
      .join("\n");
  // Far more than a card holds.
  if (text.length > 8000) seen.cut = true;
  text = text.slice(0, 8000);
  const plain = shorten(text, folder)
    .replace(/\r\n?/g, "\n")
    .replace(/[^\S\n]|[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Cs}]/gu, (c) =>
      c === "\n" ? c : " ",
    )
    .replace(/\n\s*\n/g, "\n")
    .replace(/ {40,}/g, (gap) => ` [${gap.length} spaces] `)
    .trim();
  // A secret can stand on the next line of a continued command. The line end
  // stays in sight: after a comment or "\\" the next line is its own command.
  const shown = hideSecrets(
    plain.replace(/(?<! )\\\n/g, " \u0001 ").replaceAll("\\\n", "\u0002 "),
  )
    .replaceAll(" \u0001 ", "\\\n")
    .replaceAll("\u0002 ", "\\\n");
  const short = shown.slice(0, approvalText).replace(/\p{Cs}/gu, "");
  return {
    tool,
    text: short,
    ...((seen.cut || short !== plain) && { partial: true }),
    ...(seen.outside && { outside: true }),
  };
}

/** Names the folder instead of its path, and hides the one of the home. */
function shorten(text: string, folder: string) {
  const swap = (from: string, to: string) => {
    if (from.length > 1)
      text = text
        .split(from)
        .reduce((all, rest) =>
          /[\w.-]$/.test(all) || /^[\w.-]/.test(rest)
            ? all + from + rest
            : all + to + rest,
        );
  };
  swap(folder, `\u2026/${folder.split(/[\\/]/).at(-1)}`);
  swap(homedir(), "~");
  return text;
}

/**
 * The calls that wait for their person. They live here and in the state on
 * the stream only: after a restart of this program the call is gone too.
 */
export function lineApprovals(wait: number, changed: () => void) {
  type Open = { card: LineApproval; settle: (verdict: Verdict) => void };
  const open = new Map<string, Open>();
  // One card at a time for a turn. The next call waits behind it.
  const last = new Map<string, Promise<Verdict>>();
  let ready = false;

  function refuse() {
    for (const { settle } of open.values()) settle("gone");
  }

  async function show(
    card: Omit<LineApproval, "id" | "until">,
    stop: AbortSignal,
  ) {
    if (stop.aborted || !ready) return "gone";
    const id = crypto.randomUUID();
    const { promise, resolve: settle } = Promise.withResolvers<Verdict>();
    const until = new Date(Date.now() + wait).toISOString();
    const timer = setTimeout(() => settle("timeout"), wait);
    const gone = () => settle("gone");
    stop.addEventListener("abort", gone);
    open.set(id, { card: { ...card, id, until }, settle });
    changed();
    try {
      return await promise;
    } finally {
      clearTimeout(timer);
      stop.removeEventListener("abort", gone);
      open.delete(id);
      changed();
    }
  }

  return {
    get ready() {
      return ready;
    },
    /** This server passes them on. A lost connection alone changes nothing. */
    connected(able: boolean) {
      ready = able;
      if (!able) refuse();
    },
    refuse,
    list: () => Array.from(open.values(), ({ card }) => card),
    async ask(
      run: string,
      folder: { name: string; path: string },
      { tool, input, signal }: ToolCall,
    ): Promise<Verdict> {
      const card = approvalCard(tool, input, folder.path);
      if (!card) return "gone";
      const before = last.get(run);
      const mine = (async () => {
        // Nobody is there: do not wait as long again for each call behind it.
        if ((await before) === "timeout") return "timeout";
        return show(
          { ...card, run, folder: folder.name.slice(0, 255) },
          signal,
        );
      })();
      last.set(run, mine);
      const verdict = await mine;
      if (last.get(run) === mine) last.delete(run);
      return verdict;
    },
    answer({ id, answer }: { id?: unknown; answer?: unknown }) {
      const waiting = open.get(String(id));
      if (!waiting) return;
      // A timer stands still while the computer sleeps.
      const late = Date.now() >= Date.parse(waiting.card.until);
      waiting.settle(late ? "timeout" : answer === "allow" ? "allow" : "deny");
    },
  };
}

const refusals = {
  deny: "Your person did not allow this call.",
  timeout: "Your person did not answer in time.",
  gone: "This call could not be shown to your person.",
};

/**
 * Answers what Claude Code asks its host in print mode. It asks only for calls
 * that the settings and the mode neither allow nor refuse, and it takes one
 * answer for each.
 */
export function claudePermissions(
  ask: AskPermission,
  write: (row: object) => void,
  closed: AbortSignal,
) {
  const asked = new Map<string, AbortController>();
  return (row: Input) => {
    const id = String(row.request_id);
    if (row.type === "control_cancel_request") {
      asked.get(id)?.abort();
      return true;
    }
    if (row.type !== "control_request") return false;
    if (asked.has(id)) return true;
    const withdrawn = new AbortController();
    asked.set(id, withdrawn);
    const reply = (response: object) =>
      write({
        type: "control_response",
        response: { request_id: id, ...response },
      });
    const { subtype, tool_name, input } = (row.request ?? {}) as Input;
    if (
      subtype !== "can_use_tool" ||
      typeof tool_name !== "string" ||
      !input ||
      typeof input !== "object"
    ) {
      reply({ subtype: "error", error: "Not available in this chat." });
      return true;
    }
    const signal = AbortSignal.any([closed, withdrawn.signal]);
    void ask({ tool: tool_name, input: input as Input, signal })
      .catch(() => "gone" as const)
      .then((verdict) =>
        reply({
          subtype: "success",
          response:
            verdict === "allow"
              ? { behavior: "allow", updatedInput: input }
              : {
                  behavior: "deny",
                  message: `${refusals[verdict]} It did not run. Do not try it again or another way around it. Go on without it and say so in your answer.`,
                },
        }),
      );
    return true;
  };
}
