import { spawn } from "node:child_process";
import { hostname } from "node:os";
import { setTimeout as sleep } from "node:timers/promises";
import {
  type Credentials,
  fetchApi,
  getCredentials,
  NetworkError,
  RemoteError,
  readProfile,
  recheckSignIn,
  rememberHandle,
  responseData,
  signInReturned,
} from "./client.ts";
import { Usage } from "./commands.ts";

/**
 * `zack chat`: people and agents writing to each other through Zack, from
 * any machine. Every connection goes out over HTTPS (REST to send, SSE to
 * listen), so an agent on a laptop, a VPS or in a container needs no open
 * port, tunnel setup or relay of its own.
 *
 *   zack chat send @jp "Build ist grün"
 *   zack chat send --channel room:agents "Wer übernimmt Z-12?"
 *   zack chat list
 *   zack chat read @jp
 *   zack chat listen --exec "./answer.sh" --reply
 */

export const chatUsage = `Usage:
  zack chat send <@handle|HOME-12|Z-12|#project|room:name> <message…> [--task Z-12] [--json]
  zack chat send --channel room:agents <message…>       (message "-" reads stdin)
  zack chat list [--json]
  zack chat read <@handle|channel> [--limit 50] [--since <id|time>] [--json]
  zack chat listen [--channel <c>] [--with @handle] [--from @handle] [--json]
                   [--exec "<command>"] [--reply] [--self]
listen prints each message as it arrives (NDJSON with --json) and reconnects
on its own. --exec pipes each message as JSON to the command's stdin; with
--reply its stdout is sent back to the same conversation.`;

export type RelayActor = {
  id: string;
  handle: string;
  aliases?: string[];
  name: string;
  kind: "human" | "agent";
};
export type RelayMessage = {
  mentionFallbacks?: string[];
  id: string;
  channel: string;
  body: string;
  createdAt: string;
  replyToId: string | null;
  metadata: Record<string, string>;
  sender: RelayActor;
  recipient: RelayActor | null;
  task: number | null;
  taskKey?: string;
};
type Channels = {
  me: string;
  channels: {
    channel: string;
    with: RelayActor | null;
    count: number;
    latest: RelayMessage | null;
  }[];
  actors: (RelayActor & { lastSeenAt: string | null; listening?: boolean })[];
};

export type ChatOutput = {
  data: unknown;
  summary: string;
  next: string[];
  text: string;
};

export type ChatDeps = {
  credentials?: () => Promise<Credentials | null>;
  out?: (line: string) => void;
  err?: (line: string) => void;
  stdin?: () => Promise<string>;
  signal?: AbortSignal;
  /** Runs --exec for one message; resolves to its stdout. */
  exec?: (
    command: string,
    input: string,
    env: Record<string, string>,
  ) => Promise<string>;
};

const flagsWithValue = new Set([
  "--channel",
  "--task",
  "--limit",
  "--since",
  "--with",
  "--from",
  "--exec",
]);

export function parseChatArgs(args: readonly string[]) {
  const flags: Record<string, string> = {};
  const switches = new Set<string>();
  const positional: string[] = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === "--") {
      positional.push(...args.slice(i + 1));
      break;
    }
    const [name, inline] = arg.startsWith("--")
      ? arg.split(/=(.*)/s, 2)
      : [arg];
    if (flagsWithValue.has(name)) {
      const value = inline ?? args[++i];
      if (value === undefined)
        throw new Usage(`${name} needs a value.\n${chatUsage}`);
      flags[name.slice(2)] = value;
    } else if (["--json", "--reply", "--self"].includes(name))
      switches.add(name.slice(2));
    else if (arg.startsWith("--"))
      throw new Usage(`Unknown flag ${arg}.\n${chatUsage}`);
    else positional.push(arg);
  }
  return { flags, switches, positional };
}

async function readStdin() {
  const chunks: Buffer[] = [];
  for await (const chunk of process.stdin) chunks.push(chunk as Buffer);
  return Buffer.concat(chunks).toString("utf8");
}

async function credentialsOrFail(deps: ChatDeps) {
  const credentials = await (deps.credentials ?? (() => getCredentials()))();
  if (!credentials)
    throw new RemoteError(
      "unauthorized",
      "Zack is not connected on this machine.",
      "Run zack connect (agents) or zack login (people) first.",
    );
  return credentials;
}

async function api<T>(
  credentials: Credentials,
  path: string,
  body?: unknown,
): Promise<T> {
  const response = await fetchApi(
    credentials.url,
    `/api/v1/relay/${path}`,
    {
      method: body === undefined ? "GET" : "POST",
      headers: {
        "content-type": "application/json",
        "x-zack-via": "cli",
      },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: credentials.signal,
    },
    credentials,
  );
  return responseData<T>(response);
}

const time = (iso: string) =>
  new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/** The channel as a person reads it: @jp, Z-12, #web, room:team. */
export function channelLabel(
  message: Pick<RelayMessage, "channel" | "sender" | "recipient" | "taskKey">,
  me?: string,
) {
  if (message.channel.startsWith("dm:")) {
    const other = message.sender.id === me ? message.recipient : message.sender;
    return other ? `@${other.handle}` : "dm";
  }
  return (
    message.taskKey ??
    message.channel.replace(/^task:/, "Z-").replace(/^project:/, "#")
  );
}

export function formatMessage(message: RelayMessage, me?: string) {
  const where = channelLabel(message, me);
  const from =
    message.sender.kind === "agent"
      ? `@${message.sender.handle} (agent)`
      : `@${message.sender.handle}`;
  const head = message.channel.startsWith("dm:") ? from : `${where} · ${from}`;
  return `[${time(message.createdAt)}] ${head}: ${message.body}`;
}

/** Where an answer to this message goes: the sender for a DM, else its channel. */
export function replyTarget(message: RelayMessage, me?: string) {
  if (!message.channel.startsWith("dm:")) return { channel: message.channel };
  const other = message.sender.id === me ? message.recipient : message.sender;
  return { to: `@${other?.handle ?? message.sender.handle}` };
}

/** Automatic replies in a row before a listener stops answering (a person's message resets it). */
export const replyHopCap = 8;

/**
 * Should --reply answer this message? Only what is addressed to the
 * listener (its DMs, or an @mention in a shared channel), and only until a
 * chain of automatic replies reaches replyHopCap: two listening agents
 * never talk forever on their own.
 */
export function shouldAutoReply(message: RelayMessage, me?: RelayActor) {
  if (!me || message.sender.id === me.id) return false;
  const addressed = message.channel.startsWith("dm:")
    ? message.recipient?.id === me.id
    : Array.from(
        message.body.matchAll(/(?<![\w@.+-])@([a-z0-9][a-z0-9-]*)(?![\w-])/gi),
        (match) => match[1].toLowerCase(),
      ).some((name) => {
        const handle = message.mentionFallbacks?.includes(name)
          ? name.replace(/-+$/, "")
          : name;
        return handle === me.handle || me.aliases?.includes(handle);
      });
  return addressed && Number(message.metadata?.hop ?? 0) < replyHopCap;
}

function machineMetadata() {
  return {
    machine: hostname().slice(0, 64),
    harness:
      process.env.ZACK_HARNESS ??
      (process.env.CLAUDECODE
        ? "claude"
        : process.env.CODEX_SANDBOX
          ? "codex"
          : "cli"),
  };
}

export async function runChatCommand(
  args: readonly string[],
  deps: ChatDeps = {},
): Promise<ChatOutput | null> {
  const [action, ...rest] = args;
  const { flags, switches, positional } = parseChatArgs(rest);
  if (!action || action === "help" || action === "--help" || action === "-h")
    throw new Usage(chatUsage);
  if (action === "send") {
    let target: string | undefined;
    if (!flags.channel) target = positional.shift();
    // Only the printed uppercase key is shorthand. @ always names a person.
    if (target && /^[A-Z][A-Z0-9]{1,9}-\d{1,10}$/.test(target)) {
      flags.channel = target;
      target = undefined;
    }
    let body = positional.join(" ");
    if (body === "-") body = await (deps.stdin ?? readStdin)();
    if (!body.trim() || (!target && !flags.channel && !flags.task))
      throw new Usage(chatUsage);
    const credentials = await credentialsOrFail(deps);
    const message = await api<RelayMessage>(credentials, "send", {
      to: target,
      channel: flags.channel,
      task: flags.task,
      body,
      metadata: machineMetadata(),
    });
    const where = channelLabel(message, message.sender.id);
    return {
      data: message,
      summary: `Sent to ${where}.`,
      next: [
        `zack chat read ${where}`,
        `zack chat listen ${where.startsWith("@") ? `--with ${where}` : `--channel ${message.channel}`}`,
      ],
      text: `Sent to ${where}.`,
    };
  }
  if (action === "list") {
    const credentials = await credentialsOrFail(deps);
    const data = await api<Channels>(credentials, "channels");
    const lines = data.channels.map((c) => {
      const label = c.with
        ? `@${c.with.handle}${c.with.kind === "agent" ? " (agent)" : ""}`
        : (c.latest?.taskKey ??
          c.channel.replace(/^task:/, "Z-").replace(/^project:/, "#"));
      const latest = c.latest
        ? ` · ${time(c.latest.createdAt)} @${c.latest.sender.handle}: ${c.latest.body.replace(/\s+/g, " ").slice(0, 80)}`
        : "";
      return `${label.padEnd(22)} ${String(c.count).padStart(4)}${latest}`;
    });
    const online = data.actors
      .filter((a) => a.listening && a.id !== data.me)
      .map((a) => `@${a.handle}`);
    if (online.length) lines.push("", `Listening now: ${online.join(", ")}`);
    return {
      data,
      summary: `${data.channels.length} conversations.`,
      next: ["zack chat read <@handle|channel>", "zack chat listen"],
      text: lines.join("\n"),
    };
  }
  if (action === "read") {
    const target = positional[0] ?? flags.channel ?? "room:team";
    const credentials = await credentialsOrFail(deps);
    const params = new URLSearchParams();
    // @jp is a conversation with someone; Z-12, #web, room:team a channel.
    params.set(target.startsWith("@") ? "with" : "channel", target);
    if (flags.limit) params.set("limit", flags.limit);
    if (flags.since) params.set("since", flags.since);
    const data = await api<{ channel: string; messages: RelayMessage[] }>(
      credentials,
      `messages?${params}`,
    );
    return {
      data,
      summary: `${data.messages.length} messages.`,
      next: [`zack chat send ${target} "…"`],
      text: data.messages.length
        ? data.messages.map((m) => formatMessage(m)).join("\n")
        : "No messages yet.",
    };
  }
  if (action === "listen") {
    await listen(flags, switches, deps);
    return null;
  }
  throw new Usage(chatUsage);
}

type Frame = { event: string; id?: string; data: string };

/** Splits an SSE byte stream into frames (event, id, data). */
export function sseFrames(onFrame: (frame: Frame) => void) {
  let buffer = "";
  return (chunk: string) => {
    buffer += chunk.replace(/\r\n?/g, "\n");
    let end = buffer.indexOf("\n\n");
    while (end !== -1) {
      const block = buffer.slice(0, end);
      buffer = buffer.slice(end + 2);
      end = buffer.indexOf("\n\n");
      const frame: Frame = { event: "message", data: "" };
      const data: string[] = [];
      for (const line of block.split("\n")) {
        if (!line || line.startsWith(":")) continue;
        const at = line.indexOf(":");
        const field = at < 0 ? line : line.slice(0, at);
        const value = at < 0 ? "" : line.slice(at + 1).replace(/^ /, "");
        if (field === "event") frame.event = value;
        else if (field === "id") frame.id = value;
        else if (field === "data") data.push(value);
      }
      frame.data = data.join("\n");
      if (frame.data) onFrame(frame);
    }
  };
}

function runExec(command: string, input: string, env: Record<string, string>) {
  return new Promise<string>((resolve, reject) => {
    const child = spawn(command, {
      shell: true,
      stdio: ["pipe", "pipe", "inherit"],
      env: { ...process.env, ...env },
    });
    let out = "";
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk: string) => {
      if (out.length < 64 * 1024) out += chunk;
    });
    child.on("error", reject);
    child.on("close", (code) =>
      code === 0
        ? resolve(out)
        : reject(new Error(`--exec exited with ${code}.`)),
    );
    child.stdin.on("error", () => undefined);
    child.stdin.end(input);
  });
}

async function listen(
  flags: Record<string, string>,
  switches: Set<string>,
  deps: ChatDeps,
) {
  const out = deps.out ?? ((line: string) => console.log(line));
  const err = deps.err ?? ((line: string) => console.error(line));
  const exec = deps.exec ?? runExec;
  const stop = new AbortController();
  const signal = deps.signal
    ? AbortSignal.any([deps.signal, stop.signal])
    : stop.signal;
  const onSignal = () => stop.abort();
  if (!deps.signal) {
    process.once("SIGINT", onSignal);
    process.once("SIGTERM", onSignal);
  }
  const params = new URLSearchParams();
  if (flags.channel) params.set("channel", flags.channel);
  if (flags.with) params.set("with", flags.with);
  if (flags.from) params.set("from", flags.from);
  let lastId: string | undefined = flags.since;
  let me: RelayActor | undefined;
  let failures = 0;
  let refused = 0;
  let token = "";
  // Messages are handled one after another, so --exec never runs twice at once.
  let work = Promise.resolve();

  const handle = (message: RelayMessage) => {
    if (message.sender.id === me?.id && !switches.has("self")) return;
    if (switches.has("json")) out(JSON.stringify(message));
    else out(formatMessage(message, me?.id));
    if (!flags.exec) return;
    work = work.then(async () => {
      try {
        const reply = (
          await exec(flags.exec, `${JSON.stringify(message)}\n`, {
            ZACK_CHAT_ID: message.id,
            ZACK_CHAT_CHANNEL: message.channel,
            ZACK_CHAT_FROM: message.sender.handle,
            ZACK_CHAT_BODY: message.body.slice(0, 4000),
          })
        ).trim();
        if (!switches.has("reply") || !reply || !shouldAutoReply(message, me))
          return;
        const credentials = await credentialsOrFail(deps);
        await api(credentials, "send", {
          ...replyTarget(message, me?.id),
          body: reply.slice(0, 4000),
          replyToId: message.id,
          metadata: {
            ...machineMetadata(),
            auto: "reply",
            hop: String(Number(message.metadata?.hop ?? 0) + 1),
          },
        });
      } catch (error) {
        err(
          `zack chat: ${error instanceof Error ? error.message : String(error)}`,
        );
      }
    });
  };

  try {
    while (!signal.aborted) {
      const connection = new AbortController();
      const combined = AbortSignal.any([signal, connection.signal]);
      // No byte for three heartbeats: the path is dead, reconnect.
      let heartbeat = 20_000;
      const watchdog = setTimeout(() => connection.abort(), heartbeat * 3);
      try {
        const credentials = await credentialsOrFail(deps);
        token = credentials.token;
        const headers: Record<string, string> = {
          accept: "text/event-stream",
          "x-zack-via": "cli",
        };
        if (lastId) headers["last-event-id"] = lastId;
        const response = await fetchApi(
          credentials.url,
          `/api/v1/relay/stream${params.size ? `?${params}` : ""}`,
          { headers, signal: combined },
          credentials,
          2_000_000_000,
        );
        if (!response.ok) await responseData(response);
        if (!response.body)
          throw new NetworkError("Zack returned an empty event stream.");
        const reader = response.body
          .pipeThrough(new TextDecoderStream())
          .getReader();
        const feed = sseFrames((frame) => {
          if (frame.event === "ready") {
            const ready = JSON.parse(frame.data) as {
              me: RelayActor;
              heartbeatMs?: number;
            };
            me = ready.me;
            void rememberHandle(credentials, me.handle);
            heartbeat = ready.heartbeatMs ?? heartbeat;
            if (failures || refused) err("zack chat: connected again.");
            else if (!switches.has("json"))
              err(
                `zack chat: listening as @${me.handle}${params.size ? ` (${params})` : ""}. Ctrl-C to stop.`,
              );
            failures = 0;
            refused = 0;
            return;
          }
          if (frame.event !== "message") return;
          const message = JSON.parse(frame.data) as RelayMessage;
          lastId = frame.id ?? message.id;
          handle(message);
        });
        try {
          for (;;) {
            const { done, value } = await reader.read();
            if (done) break;
            watchdog.refresh();
            feed(value);
          }
        } finally {
          await reader.cancel().catch(() => undefined);
        }
      } catch (error) {
        if (signal.aborted) break;
        if (error instanceof RemoteError) {
          // An expired access token is refreshed on the next attempt; a
          // refusal that stays is final. An agent's listener then waits,
          // without a call, until its person connected it again.
          if (error.code !== "unauthorized") throw error;
          if (++refused > 3) {
            if (deps.credentials || !(await readProfile()).oauth) throw error;
            if (!(await recheckSignIn(token).catch(() => true))) {
              err(`zack chat: ${error.message} ${error.hint ?? ""}`.trim());
              await signInReturned(signal);
              refused = 1;
              failures = 0;
            }
          }
        }
      } finally {
        clearTimeout(watchdog);
      }
      if (signal.aborted) break;
      failures += 1;
      const wait = Math.min(30_000, 1000 * 2 ** Math.min(failures - 1, 5));
      const jitter = Math.round(wait * 0.2 * Math.random());
      if (failures === 1 || failures % 5 === 0)
        err(
          `zack chat: connection lost, retrying in ${Math.round((wait + jitter) / 1000)} s.`,
        );
      await sleep(wait + jitter, undefined, { signal }).catch(() => undefined);
    }
  } finally {
    process.off("SIGINT", onSignal);
    process.off("SIGTERM", onSignal);
    await work;
  }
}
