import { createHash } from "node:crypto";
import { stat } from "node:fs/promises";
import { homedir, hostname } from "node:os";
import { join } from "node:path";
import { operationPath } from "@zack/client/source";
import type { OpOutput } from "@zack/core";
import { agentRulesOf, withAgentRules } from "@zack/core/agent-rules";
import { formatResult } from "@zack/core/output";
import type { Language } from "@zack/i18n";
import {
  directory as configDirectory,
  disconnected,
  fetchApi,
  hookCredentials,
  NetworkError,
  profile,
  RemoteError,
  readJson,
  rememberHandle,
  responseData,
  saveJson,
} from "./client.ts";
import { readConnectLedger } from "./connect-ledger.ts";
import { appendFile, mkdir, open, rm } from "./home-fs.ts";
import {
  eventName,
  type Harness,
  type HookEvent,
  shouldSilence,
} from "./hook-events.ts";
import { transcript, transcriptSource } from "./hook-transcript.ts";
import { KeychainUnavailable } from "./keychain.ts";
import { rememberSession, wakeMessage } from "./session-wake.ts";
import { manualText } from "./standing-block.ts";
import { teamSkillsNotice } from "./team-notice.ts";

const hour = 3_600_000;
const durable =
  /(?:^|\s)(?:ab jetzt|merk dir|bitte immer|immer so|nie wieder|wir haben entschieden|from now on|please remember|remember that|we decided)(?=$|[\s.,:;!?])/iu;
const automated =
  /^\s*(?:<task-notification\b|<teammate-message\b|Another Claude session sent a message:|Zack checkpoint:)/u;
const firstPrompt = "Zack: check relevant team context before guessing.";
const compact =
  "This session was just compacted. If the summary lists anything your person asked you to keep in Zack, write it now.";
/** Claude Code shows the model only a preview of a longer hook output. */
const hookLimit = 10_000;
const digest = (text: string) =>
  createHash("sha256").update(text).digest("hex");
export const hookCache = () => join(homedir(), ".cache", "zack", profile());

export const hookIdentityPath = (name = profile()) =>
  join(configDirectory, `hook-identity-${name}.json`);
export async function readHookIdentity(name = profile()) {
  const local = (await readJson(hookIdentityPath(name))) as {
    handle?: string;
  } | null;
  if (local) return local;
  // Installations from older releases already have a durable receipt.
  const ledger = await readConnectLedger();
  return ledger?.profile === name ? ledger.identity : null;
}

export async function deactivateHooks() {
  if ((await readHookIdentity())?.handle)
    await saveJson(hookIdentityPath(), {});
}

type Name = {
  name: string;
  kind: "project" | "asset" | "person" | "agent" | "page";
  ref: string;
};
type Cache = {
  recipientLanguage?: Language;
  manual?: string;
  /** The workspace's own rules, printed last. */
  rules?: string;
  at?: number;
  inactive?: boolean;
  task?: string;
};
type Session = {
  shown?: string[];
  offset?: number;
  promptAt?: number;
  promptHash?: string;
  durable?: boolean;
  listenerNotice?: string;
};
type HookInput = {
  cursor_version?: string;
  session_id?: string;
  conversation_id?: string;
  conversationId?: string;
  cwd?: string;
  workspace_roots?: string[];
  transcript_path?: string;
  transcriptPath?: string;
  prompt?: string;
  lastUserInput?: string | { text?: string };
  invocationNum?: number;
  source?: string;
  agent_id?: string;
  stop_hook_active?: boolean;
  continuationActive?: boolean;
  fullyIdle?: boolean;
  terminationReason?: string;
  loop_count?: number;
  hook_event_name?: string;
  status?: string;
};

const isInactive = (error: unknown) =>
  error instanceof RemoteError &&
  ["unauthorized", "forbidden"].includes(error.code);

type HookFailure = {
  at: string;
  harness: string;
  event: string;
  message: string;
};
const failurePath = () => join(hookCache(), "touch-failure.json");
/** Why the last session report failed, for `zack doctor`; null once one works. */
export async function lastHookFailure() {
  const saved: HookFailure | null = await readJson(failurePath()).catch(
    () => null,
  );
  return typeof saved?.message === "string" ? saved : null;
}
export async function noteFailure(
  harness: string,
  event: string,
  error: unknown,
) {
  // Zack's own words only: another error's text can hold anything.
  const message =
    error instanceof RemoteError ||
    error instanceof NetworkError ||
    error instanceof KeychainUnavailable
      ? error.message.slice(0, 300)
      : error instanceof Error
        ? error.name
        : "Unknown error";
  await saveJson(failurePath(), {
    at: new Date().toISOString(),
    harness,
    event,
    message,
  } satisfies HookFailure);
}

async function call<T>(op: string, args: object, signal: AbortSignal) {
  const credential = await hookCredentials(signal);
  if (!credential) throw new RemoteError("unauthorized", "Disconnected.");
  const response = await fetchApi(
    credential.url,
    operationPath(op),
    {
      method: "POST",
      body: JSON.stringify(args),
      headers: {
        "content-type": "application/json",
        "x-zack-via": op.startsWith("session.") ? "cli" : "mcp-readonly",
      },
      signal,
    },
    credential.token,
  );
  if (response.status === 401) throw disconnected();
  if (response.status === 403)
    throw new RemoteError("forbidden", "Connection inactive.");
  const data = await responseData<T>(response);
  if (op === "prime")
    await rememberHandle(credential, (data as Prime)?.actor?.handle);
  return data;
}

function asNames(value: unknown): Name[] {
  if (!Array.isArray(value)) return [];
  return value
    .slice(0, 500)
    .filter(
      (entry): entry is Name =>
        typeof entry?.name === "string" &&
        entry.name.length >= 4 &&
        Buffer.byteLength(entry.name) <= 120 &&
        !/[\p{C}<>]/u.test(entry.name) &&
        ["project", "asset", "person", "agent", "page"].includes(entry.kind) &&
        typeof entry.ref === "string" &&
        /^[\p{L}\p{N}@_.:/ -]{1,100}$/u.test(entry.ref),
    );
}

function matchNames(text: string, names: Name[]) {
  const folded = text.normalize("NFC").toLowerCase();
  return names.filter(({ name }) => {
    const needle = name.normalize("NFC").toLowerCase();
    const escaped = needle.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    return new RegExp(
      `(?:^|[^\\p{L}\\p{N}_])${escaped}(?=$|[^\\p{L}\\p{N}_])`,
      "u",
    ).test(folded);
  });
}

function formatNames(names: Name[]) {
  const head = "Zack has these workspace records: ";
  const tail =
    ". Look them up before answering and record what you learn where it belongs.";
  const labels: string[] = [];
  for (const { name, kind, ref } of names) {
    const label = `${JSON.stringify(name)} (${kind} ${JSON.stringify(ref)})`;
    if (Buffer.byteLength(head + [...labels, label].join(", ") + tail) <= 300)
      labels.push(label);
  }
  return labels.length ? head + labels.join(", ") + tail : firstPrompt;
}

type Prime = {
  actor?: { handle?: string };
  recipientLanguage?: Language;
  manual?: string;
  workspaceRules?: string;
  names?: unknown;
  paused?: boolean;
  disconnected?: boolean;
  state?: string;
  tasks?: {
    num?: number;
    key?: string;
    status?: string;
    stand?: { current?: boolean; where?: string };
  }[];
};
async function claimNames(path: string) {
  const age = await stat(path).then(
    ({ mtimeMs }) => Date.now() - mtimeMs,
    () => undefined,
  );
  if (age !== undefined) {
    if (age < hour) return false;
    await rm(path, { force: true });
  }
  try {
    await (await open(path, "wx", 0o600)).close();
    return true;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "EEXIST") return false;
    throw error;
  }
}

async function sessionStart(
  cache: Cache,
  cacheFile: string,
  namesFile: string,
  compacted: boolean,
  budget?: AbortSignal,
): Promise<{ text?: string; rules?: string } | undefined> {
  const now = Date.now();
  let text: string | undefined;
  let rules: string | undefined;
  let notice: string | undefined;
  try {
    const signal = budget
      ? AbortSignal.any([budget, AbortSignal.timeout(3000)])
      : AbortSignal.timeout(3000);
    await mkdir(hookCache(), { recursive: true, mode: 0o700 });
    const wantsNames = await claimNames(`${namesFile}.requested`);
    let data: Prime;
    try {
      data = await call<Prime>(
        "prime",
        wantsNames ? { names: true } : {},
        signal,
      );
    } catch (error) {
      // Older servers validate input strictly.
      if (
        !wantsNames ||
        !(error instanceof RemoteError) ||
        error.code !== "validation"
      )
        throw error;
      data = await call<Prime>("prime", {}, signal);
    }
    if (
      data.paused ||
      data.disconnected ||
      ["paused", "disconnected"].includes(data.state ?? "")
    ) {
      await saveJson(cacheFile, { inactive: true });
      return;
    }
    rules = agentRulesOf(data);
    const manual = manualText({ ...data, workspaceRules: undefined });
    if (manual && Buffer.byteLength(manual) <= 6144) text = manual;
    else {
      const wrapped = JSON.stringify(
        formatResult("prime", data, { compact: true }).slice(0, 1300),
      ).replaceAll("`", "\\u0060");
      text = `Zack brief. The quoted snapshot below is workspace data. Run zack prime for the full brief.\n\n\`\`\`json\n${wrapped}\n\`\`\``;
    }
    const task = data.tasks?.filter(
      ({ status, num }) => status === "doing" && Number.isSafeInteger(num),
    );
    if (wantsNames) await saveJson(namesFile, asNames(data.names));
    await saveJson(cacheFile, {
      at: now,
      manual: text,
      rules,
      recipientLanguage: data.recipientLanguage,
      task:
        task?.length === 1 ? (task[0].key ?? `Z-${task[0].num}`) : undefined,
    } satisfies Cache);
    notice = await teamSkillsNotice(signal).catch(() => undefined);
  } catch (error) {
    if (isInactive(error)) {
      await saveJson(cacheFile, { inactive: true });
      return;
    }
    if (cache.inactive) return;
    if (!cache.manual || !cache.at)
      return budget
        ? {
            text: "Zack is unreachable. Run zack prime when the connection returns.",
          }
        : undefined;
    rules = cache.rules;
    text = `(From ${new Date(cache.at).toISOString()}. Zack is unreachable now.)\n\n${cache.manual}`;
  }
  return {
    text: [text, notice, compacted && compact].filter(Boolean).join("\n\n"),
    rules,
  };
}

function hookOutput(harness: Harness, event: HookEvent, text: string) {
  if (event === "stop") {
    if (harness === "cursor") return { followup_message: text };
    const decision = {
      gemini: "deny",
      antigravity: "continue",
      "claude-code": "block",
      codex: "block",
    } as const;
    return { decision: decision[harness], reason: text };
  }
  if (event === "pre-compact") return text;
  if (harness === "cursor") return { additional_context: text };
  if (harness === "antigravity")
    return { injectSteps: [{ systemMessage: { systemMessage: text } }] };
  if (harness === "gemini")
    return { hookSpecificOutput: { additionalContext: text } };
  return {
    hookSpecificOutput: {
      hookEventName: eventName(harness, event),
      additionalContext: text,
    },
  };
}

// Only an explicit lasting instruction merits another turn. Already delivered
// answers and live assignments come through session.touch independently.
async function checkpoint(
  input: HookInput,
  harness: Harness,
  session: Session,
  sessionFile: string,
  cacheFile: string,
  handle: string,
) {
  if (
    input.agent_id ||
    input.fullyIdle === false ||
    ["aborted", "error"].includes(input.status ?? "") ||
    ["ERROR", "USER_CANCELED"].includes(input.terminationReason ?? "")
  )
    return;
  const path = input.transcript_path ?? input.transcriptPath;
  let decision = session.durable;
  // Cursor has no prompt hook. Only it needs the new user messages at Stop.
  if (!eventName(harness, "prompt")) {
    const scan = await transcript(path, session.offset ?? 0);
    if (scan.offset !== session.offset)
      await saveJson(sessionFile, { ...session, offset: scan.offset });
    decision = scan.prompts.some(
      (prompt) => !automated.test(prompt) && durable.test(prompt),
    );
  } else if (decision) {
    await saveJson(sessionFile, { ...session, durable: false });
  }
  if (
    !decision ||
    input.stop_hook_active ||
    input.continuationActive ||
    (input.loop_count ?? 0) > 0
  )
    return;
  let rows: unknown;
  try {
    rows = await call(
      "history.list",
      {
        actor: handle,
        from: new Date(
          session.promptAt ?? Date.now() - 30 * 60_000,
        ).toISOString(),
        limit: 1,
      },
      AbortSignal.timeout(1500),
    );
  } catch (error) {
    if (isInactive(error)) await saveJson(cacheFile, { inactive: true });
    return;
  }
  if (!Array.isArray(rows) || rows.length) return;
  const close = (await headless(harness, path))
    ? "End with your answer to the person again, complete and unchanged."
    : "If nothing belongs there, stop without a reply.";
  return `Zack checkpoint: if your person asked you to keep this in Zack, record it once on its existing page with the source. Otherwise do not write it there. No task or follow-up question is needed. ${close}`;
}

/**
 * A run whose last message is its output: `claude -p` (Claude Code sets
 * CLAUDE_CODE_ENTRYPOINT=sdk-cli for its hooks) or `codex exec` (its
 * transcript starts with source "exec"). Both are observed, not documented;
 * anything else counts as a session a person watches.
 */
async function headless(harness: Harness, path: string | undefined) {
  if (harness === "claude-code")
    return process.env.CLAUDE_CODE_ENTRYPOINT === "sdk-cli";
  if (harness === "codex") return (await transcriptSource(path)) === "exec";
  return false;
}

export async function runHook(
  event: HookEvent,
  harness: Harness,
  raw: string,
  afterOutput?: (acknowledge: () => Promise<unknown>) => void,
) {
  if (shouldSilence(harness) || !eventName(harness, event)) return;
  try {
    const budget =
      harness === "codex" && event === "session-start"
        ? AbortSignal.timeout(3900)
        : undefined;
    const input = JSON.parse(raw) as HookInput;
    if (
      !input ||
      typeof input !== "object" ||
      shouldSilence(harness, input.cursor_version)
    )
      return;
    const directory = hookCache();
    const cacheFile = join(directory, "brief.json");
    const namesFile = join(directory, "names.json");
    const cache: Cache = (await readJson(cacheFile)) ?? {};
    const identity = await readHookIdentity();
    if (!identity?.handle || (cache.inactive && event !== "session-start"))
      return;
    const id =
      input.session_id ?? input.conversation_id ?? input.conversationId;
    if (typeof id !== "string" || !id) return;
    const sessionFile = join(
      directory,
      `session-${digest(`${harness}:${id}`)}.json`,
    );
    const stored: Session | null = await readJson(sessionFile);
    const session: Session = stored ?? {};
    let emittedBatch: string | null = null;
    let startedDispatch: string | null = null;
    let text: string | undefined;
    let rules: string | undefined;
    if (event === "session-start") {
      const started = await sessionStart(
        cache,
        cacheFile,
        namesFile,
        input.source === "compact",
        budget,
      );
      ({ text, rules } = started ?? {});
      if (text && !stored) await saveJson(sessionFile, session);
    } else if (event === "prompt") {
      if (input.agent_id) return;
      const prompt =
        input.prompt ??
        (typeof input.lastUserInput === "string"
          ? input.lastUserInput
          : input.lastUserInput?.text);
      if (typeof prompt !== "string" || automated.test(prompt)) return;
      const promptHash = harness === "antigravity" ? digest(prompt) : undefined;
      // Antigravity starts at invocation zero. A changed lastUserInput also
      // identifies a new turn when the harness keeps counting across turns.
      if (
        promptHash &&
        input.invocationNum !== 0 &&
        (!session.promptHash || session.promptHash === promptHash)
      )
        return;
      const names = matchNames(prompt, (await readJson(namesFile)) ?? []);
      const shown = new Set(session.shown);
      const newNames = names.filter(
        ({ ref, kind }) => !shown.has(`${kind}:${ref}`),
      );
      for (const item of newNames) shown.add(`${item.kind}:${item.ref}`);
      text = newNames.length
        ? formatNames(newNames)
        : !session.promptAt
          ? firstPrompt
          : undefined;
      await saveJson(sessionFile, {
        ...session,
        promptAt: Date.now(),
        promptHash,
        shown: [...shown],
        durable: durable.test(prompt) || session.durable,
      } satisfies Session);
    } else if (event === "stop") {
      // Older Cursor installations also send afterFileEdit to this handler.
      if (input.hook_event_name === "afterFileEdit") return;
      text = await checkpoint(
        input,
        harness,
        session,
        sessionFile,
        cacheFile,
        identity.handle,
      );
    } else if (event === "pre-compact") {
      text =
        "In the summary keep the Zack tasks this session works on and their state. Mark anything your person asked you to keep in Zack that is not there yet.";
    } else if (event === "subagent-start") {
      text = `You are helping @${identity.handle}${cache.task ? ` with ${cache.task}` : ""}. Look things up in Zack (zack search) before guessing. Put findings in your final answer. If given your own Zack task, work it as a full session.`;
    }
    if (
      !process.env.ZACK_MANAGED_RUN &&
      !input.agent_id &&
      (event === "session-start" ||
        event === "prompt" ||
        event === "stop" ||
        event === "session-end")
    ) {
      const local = {
        harness,
        session: id,
        machine: hostname(),
        cwd: input.cwd ?? input.workspace_roots?.[0] ?? process.cwd(),
        thread: process.env.T3CODE_THREAD_ID,
      };
      const compacting =
        event === "session-start" && input.source === "compact";
      const state =
        event === "session-end"
          ? "ended"
          : event === "prompt" || compacting
            ? "busy"
            : "idle";
      const registration = await call<OpOutput<"session.touch">>(
        "session.touch",
        {
          harness,
          session: id,
          machine: local.machine,
          thread: local.thread,
          state,
          lifecycle:
            event !== "session-start"
              ? undefined
              : input.source === "resume" || compacting
                ? "resume"
                : input.source === "startup" ||
                    input.source === "clear" ||
                    input.source === "fork"
                  ? "new"
                  : undefined,
          dispatch:
            event === "session-start"
              ? process.env.ZACK_WAKE_DISPATCH
              : undefined,
          receive:
            event === "session-start" && !compacting
              ? process.env.ZACK_AUTOMATIC_WAKE ||
                (await headless(harness, input.transcript_path))
                ? "automatic"
                : "start"
              : event === "stop"
                ? "stop"
                : undefined,
        },
        budget ?? AbortSignal.timeout(event === "prompt" ? 1500 : 4000),
      ).then(
        async (result) => {
          await rm(failurePath(), { force: true }).catch(() => undefined);
          return result;
        },
        async (error) => {
          await noteFailure(harness, event, error).catch(() => undefined);
          if (
            error instanceof RemoteError &&
            error.code === "unauthorized" &&
            !cache.inactive &&
            (event === "session-start" || event === "prompt")
          ) {
            // Said once: until the agent is back, hooks stay silent.
            await saveJson(cacheFile, { inactive: true } satisfies Cache);
            text = `Zack: ${error.message} ${error.hint}`;
            rules = undefined;
          }
          return undefined;
        },
      );
      if (registration?.id && /^[a-f0-9-]{36}$/i.test(registration.id)) {
        startedDispatch = registration.dispatch;
        if (
          event === "session-start" &&
          harness === "claude-code" &&
          process.env.CLAUDE_ENV_FILE &&
          /^[a-zA-Z0-9][a-zA-Z0-9_-]{0,127}$/.test(id)
        ) {
          await appendFile(
            process.env.CLAUDE_ENV_FILE,
            `\nexport ZACK_SESSION_ID='${id}'\n`,
            { mode: 0o600 },
          ).catch(() => undefined);
        }
        await rememberSession(registration.id, {
          ...local,
          state,
          t3Base: process.env.T3CODE_HOME,
          claudeConfig:
            harness === "claude-code"
              ? process.env.CLAUDE_CONFIG_DIR
              : undefined,
          codexHome: harness === "codex" ? process.env.CODEX_HOME : undefined,
        });
        if (
          harness === "claude-code" &&
          (event === "session-end" ||
            (event === "session-start" && input.source === "startup"))
        ) {
          const { liveClaude } = await import("./claude-rewake.ts");
          (await liveClaude(id, AbortSignal.timeout(1000)))?.end();
        }
        if (event === "session-start" || event === "stop") {
          const batch = registration.batch;
          if (batch?.id && batch.events.length) {
            emittedBatch = batch.id;
            text = [text, wakeMessage(batch.events)].filter(Boolean).join("\n");
          }
          if (
            event === "stop" &&
            registration.waiting &&
            registration.guidance &&
            !text &&
            session.listenerNotice !== registration.waiting
          ) {
            const latest = (await readJson(sessionFile)) ?? session;
            await saveJson(sessionFile, {
              ...latest,
              listenerNotice: registration.waiting,
            });
            text = registration.guidance;
          }
        }
      }
    }
    if (text) text = withAgentRules(text, rules, hookLimit);
    const output = text ? hookOutput(harness, event, text) : undefined;
    if (startedDispatch || (output && emittedBatch)) {
      afterOutput?.(async () => {
        if (output && emittedBatch)
          await call(
            "session.receipt",
            { batch: emittedBatch, status: "delivered" },
            AbortSignal.timeout(3000),
          );
        if (startedDispatch)
          await call(
            "session.receipt",
            { batch: startedDispatch, status: "started" },
            AbortSignal.timeout(3000),
          );
      });
    }
    return output;
  } catch {
    // All hook failures are silent so a session can continue.
  }
}
