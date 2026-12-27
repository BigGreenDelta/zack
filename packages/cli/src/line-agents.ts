import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { access, constants, readdir, realpath } from "node:fs/promises";
import { homedir } from "node:os";
import {
  basename,
  delimiter,
  dirname,
  isAbsolute,
  join,
  relative,
  sep,
} from "node:path";
import type { LineChoices, LinePick } from "@zack/core/line-model";
import { defaultLanguage, type Language, type PlainKey, t } from "@zack/i18n";
import { directory, getConfig, profile, readJson, saveJson } from "./client.ts";
import { Usage } from "./commands.ts";
import { bridgeCommand } from "./connect-harnesses.ts";
import { chmod, mkdir } from "./home-fs.ts";
import { claudeHome, codexHome } from "./hook-events.ts";
import { type AskPermission, claudePermissions } from "./line-approvals.ts";
import { codexSettings } from "./line-codex-settings.ts";
import type { TurnFiles } from "./line-files.ts";
import {
  claudeChoices,
  claudeCommand,
  claudeCommands,
  codexChoices,
  offeredCommand,
  picked,
} from "./line-model.ts";
import {
  answerLimit,
  claudeDraft,
  claudeSteps,
  claudeText,
  codexSteps,
  codexText,
  draftText,
  type Step,
} from "./line-steps.ts";
import { instruction, slashPrefix } from "./line-text.ts";
import type { turnUsage } from "./line-usage.ts";

export type FollowUps = (
  write: (prompt: string, taken: () => void) => boolean,
  closed: AbortSignal,
) => Promise<void>;

export type RunInput = LinePick & {
  /** Only the current private link, including its owner schedules. */
  privateChat?: boolean;
  schedule?: true;
  cwd?: string;
  project?: string;
  beforeInput?: (pid: number) => Promise<void>;
  command?: boolean;
  ownCommand?: string;
  language?: Language;
  usage?: ReturnType<typeof turnUsage>;
  followUps?: FollowUps;
  onReplay?: () => void;
  onDenied?: () => void;
  /** Asks the person before a call that would be refused without them. */
  onPermission?: AskPermission;
  /** Finished answers to keep if a later round fails. */
  onAnswered?: (text: string) => void;
  prompt: string;
  markdown?: boolean;
  files?: TurnFiles;
  session: { id: string; started: boolean; resumePath?: string };
  /** The session exists now; another id if the program chose its own. */
  onSession: (id: string) => Promise<void>;
  onStep?: (step: Step) => void;
  onLive?: (text: string) => void;
  onSaid?: (text: string) => void;
  signal: AbortSignal;
  env: Record<string, string>;
};
export type LineAgent = {
  ownSetup?: boolean;
  choices?: LineChoices;
  commands?: string[];
  followUps?: boolean;
  name: string;
  run: (input: RunInput) => Promise<string>;
};
/** The one sentence for the person; `detail` is for the log. */
export class AgentFailed extends Error {
  constructor(
    readonly sentence: PlainKey,
    readonly detail = "",
  ) {
    super(t("en", sentence));
  }

  get logDetail() {
    return /^(?:exit (?:\d+|null)(?:: (?:Not signed in|limit reached))?|not allowed: (?:Bash|\d+ unexpected)|more than \d+ characters|Codex does not know the conversation)$/.test(
      this.detail,
    )
      ? `: ${this.detail}`
      : "";
  }
}

export type WebServer = { name: string; url: string };
export type AgentOptions = LinePick & {
  folder: string;
  program: string;
  commands?: boolean;
  ownSetup?: boolean;
  permissionMode?: string;
  approvals?: boolean;
  web?: WebServer;
};

/**
 * Only these variables reach a built-in agent. Others could widen what it may
 * do (CLAUDE_CODE_*, CODEX_*) or are secrets it has no use for.
 */
const passed = [
  "PATH HOME USER LOGNAME LANG LANGUAGE TZ TMPDIR TEMP TMP SHELL",
  "XDG_CONFIG_HOME XDG_STATE_HOME XDG_DATA_HOME XDG_CACHE_HOME",
  // The bridge asks the system keychain for the agent's sign-in.
  "XDG_RUNTIME_DIR DBUS_SESSION_BUS_ADDRESS",
  "HTTP_PROXY HTTPS_PROXY NO_PROXY http_proxy https_proxy no_proxy NODE_USE_ENV_PROXY",
  "NODE_EXTRA_CA_CERTS SSL_CERT_FILE SSL_CERT_DIR",
  "SystemRoot SystemDrive ComSpec PATHEXT USERPROFILE APPDATA LOCALAPPDATA",
  "ZACK_URL ZACK_TOKEN_FILE ZACK_KEYCHAIN",
]
  .join(" ")
  .split(" ");
export function agentEnv(
  also: string[],
  set: Record<string, string>,
  env: NodeJS.ProcessEnv = process.env,
) {
  const kept = [...passed, ...also].flatMap((name) =>
    env[name] ? [[name, env[name]]] : [],
  );
  return { ...Object.fromEntries(kept), ZACK_PROFILE: profile(), ...set };
}

export const within = (parent: string, child: string) => {
  const rel = relative(parent, child);
  return (
    rel === "" ||
    (rel !== ".." && !rel.startsWith(`..${sep}`) && !isAbsolute(rel))
  );
};
/**
 * Makes the agent's folder and returns its real path. It must not hold or lie
 * in what the agent may never change: our state, the CLI's sign-in, and the
 * settings of the AI programs. Nor may it hold anything of the member: only an
 * empty folder is taken, or one that was taken before. Which ones were is
 * noted with our state, where the agent can neither write nor remove it.
 */
export async function agentFolder(
  folder: string,
  state: string,
  ledger = "folders.json",
) {
  await mkdir(folder, { recursive: true, mode: 0o700 });
  const real = await realpath(folder);
  await checkAgentFolder(real, state);
  const marker = join(state, ledger);
  const ours: string[] = (await readJson(marker)) ?? [];
  if (!ours.includes(real)) {
    if ((await readdir(real)).length)
      throw new Usage(
        `The agent's folder cannot be ${real}: it holds files that are not from zack line. Choose a new or an empty folder with --folder.`,
      );
    await saveJson(marker, [...ours, real]);
  }
  if (folder.startsWith(join(homedir(), "zack-line"))) await chmod(real, 0o700);
  return real;
}

export async function checkAgentFolder(real: string, state: string) {
  const guarded = [
    basename(dirname(state)) === "line" ? dirname(dirname(state)) : state,
    directory,
    claudeHome(),
    codexHome(),
    process.argv[1],
  ];
  for (const path of guarded) {
    const other = await realpath(path).catch(() => path);
    if (within(real, other) || within(other, real))
      throw new Usage(
        `The agent's folder cannot be ${real}: ${other} must stay out of its reach. Choose another one with --folder.`,
      );
  }
  if (within(real, await realpath(homedir())))
    throw new Usage(
      `The agent's folder cannot be ${real}: it holds your home folder. Choose a folder of its own with --folder.`,
    );
}

/** The full path of a program, so a service finds it without a shell. */
export async function findProgram(name: string, env = process.env) {
  if (isAbsolute(name)) return name;
  const suffixes = process.platform === "win32" ? [".exe", ".cmd", ""] : [""];
  const folders = [
    ...(env.PATH ?? "").split(delimiter).filter(isAbsolute),
    join(homedir(), ".local", "bin"),
  ];
  for (const folder of folders)
    for (const suffix of suffixes) {
      const path = join(folder, name + suffix);
      if (
        await access(path, constants.X_OK).then(
          () => true,
          () => false,
        )
      )
        return path;
    }
  throw new Usage(
    `Cannot find the program ${name}. Install it and sign in to it, or give its path with --program.`,
  );
}

// Some MCP clients and shells put their children in new process groups.
// Take the snapshot before signalling the parent and losing the ancestry.
function killDescendants(pid: number, exited = false) {
  if (exited && process.platform !== "linux") return;
  try {
    if (process.platform === "win32") {
      execFileSync("taskkill.exe", ["/PID", String(pid), "/T", "/F"], {
        stdio: "ignore",
        windowsHide: true,
        timeout: 2000,
      });
      return;
    }
    const fields =
      process.platform === "linux" ? "pid=,ppid=,sid=" : "pid=,ppid=";
    const rows = execFileSync("/bin/ps", ["-A", "-o", fields], {
      env: { LC_ALL: "C" },
      encoding: "utf8",
      timeout: 1000,
      stdio: ["ignore", "pipe", "ignore"],
    });
    const children = new Map<number, number[]>();
    const tree = new Set([pid]);
    for (const row of rows.trim().split("\n")) {
      const [id, parent, session] = row.trim().split(/\s+/).map(Number);
      if (!(id > 1 && parent > 0)) continue;
      if (session === pid) tree.add(id);
      const list = children.get(parent) ?? [];
      list.push(id);
      children.set(parent, list);
    }
    for (const parent of tree)
      for (const id of children.get(parent) ?? []) tree.add(id);
    tree.delete(pid);
    for (const id of Array.from(tree).reverse()) {
      try {
        process.kill(id, "SIGKILL");
      } catch {
        // Already gone.
      }
    }
  } catch {
    // The process group is still signalled below.
  }
}

function killAll(child: ChildProcess, signal: NodeJS.Signals) {
  try {
    // Its own group on Unix: also what the program started itself.
    if (process.platform !== "win32" && child.pid)
      process.kill(-child.pid, signal);
    else child.kill(signal);
  } catch {
    // It has ended already.
  }
}

/** For the last output of a program whose children still hold its pipes. */
const lastOutput = 1_000;
type Ended = { code: number | null; stderr: string };
/** Runs a program with the text on standard input, never as an argument. */
export async function runProgram(
  command: string,
  args: string[],
  options: {
    cwd: string;
    beforeInput?: RunInput["beforeInput"];
    env: NodeJS.ProcessEnv;
    input: string;
    keepOpen?: boolean;
    signal: AbortSignal;
    shell?: boolean;
    /** What it reports on standard error shows in our log. */
    showErrors?: boolean;
    killImmediately?: boolean;
    ownSetup?: boolean;
  },
  onStart: (child: ChildProcess, stop: () => void) => void,
): Promise<Ended> {
  options.signal.throwIfAborted();
  const child = spawn(command, args, {
    cwd: options.cwd,
    env: options.env,
    shell: options.shell ?? false,
    stdio: ["pipe", "pipe", options.showErrors ? "inherit" : "pipe"],
    detached: process.platform !== "win32",
    windowsHide: true,
  });
  let force: ReturnType<typeof setTimeout> | undefined;
  let grace: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    if (
      options.ownSetup &&
      child.pid &&
      child.exitCode === null &&
      child.signalCode === null
    )
      killDescendants(child.pid);
    if (options.killImmediately) return killAll(child, "SIGKILL");
    killAll(child, "SIGTERM");
    force ??= setTimeout(() => killAll(child, "SIGKILL"), 3_000);
  };
  options.signal.addEventListener("abort", stop);
  let stderr = "";
  child.stderr?.setEncoding("utf8").on("data", (chunk: string) => {
    stderr = (stderr + chunk).slice(-2_000);
  });
  child.stdin?.on("error", () => undefined);
  try {
    onStart(child, stop);
    const exited = new Promise<number | null>((resolve, reject) => {
      child.once("error", reject);
      child.once("close", resolve);
      // "close" waits for everybody who holds the pipes, and a child in a
      // session of its own is out of our reach.
      child.once("exit", (code) => {
        grace = setTimeout(() => resolve(code), lastOutput);
      });
    });
    // A restart can now see the child even if the listener dies just
    // after sending the first byte. Install exit handlers before the save.
    if (options.beforeInput && child.pid) {
      exited.catch(() => undefined);
      await options.beforeInput(child.pid);
    }
    if (!options.signal.aborted) {
      if (options.keepOpen) child.stdin?.write(options.input);
      else child.stdin?.end(options.input);
    }
    const code = await exited;
    options.signal.throwIfAborted();
    return { code, stderr };
  } finally {
    options.signal.removeEventListener("abort", stop);
    clearTimeout(force);
    clearTimeout(grace);
    // Nothing it left behind goes on working after its answer.
    killAll(child, "SIGKILL");
    if (options.ownSetup && child.pid) killDescendants(child.pid, true);
    for (const pipe of child.stdio) pipe?.destroy();
  }
}

export function jsonLines(
  child: ChildProcess,
  input: Pick<RunInput, "signal">,
  onRow: (row: Row) => true | undefined,
  invalid?: () => void,
) {
  if (!child.stdout) return;
  let done = false;
  function read(line: string) {
    if (!line || done || input.signal.aborted) return;
    try {
      const row = JSON.parse(line);
      if (row && typeof row === "object") done = onRow(row) === true;
      else invalid?.();
    } catch {
      invalid?.();
    }
  }
  // A tool result can be huge. Discard it up to the next newline, while
  // leaving room for a full answer even if every character was escaped.
  const limit = 2 * 1024 * 1024;
  let pending: string | undefined = "";
  child.stdout
    .setEncoding("utf8")
    .on("data", (chunk: string) => {
      if (done || input.signal.aborted) return;
      const lines = chunk.split(/\r\n?|\n/);
      for (let i = 0; i < lines.length; i++) {
        if (pending !== undefined)
          pending =
            pending.length + lines[i].length <= limit
              ? pending + lines[i]
              : undefined;
        if (pending === undefined) invalid?.();
        if (i === lines.length - 1) break;
        if (pending) read(pending);
        if (done) return;
        pending = "";
      }
    })
    .on("end", () => {
      if (pending) read(pending);
    });
}

function show(input: RunInput, steps: Step[]) {
  for (const step of steps) {
    if (input.signal.aborted) return;
    // Even a search or a spoken preview can quote an attachment.
    if (!input.files?.inputs.length) input.onStep?.(step);
    else if (!step.said) input.onStep?.({ name: step.name, text: "" });
  }
}

// biome-ignore lint/suspicious/noExplicitAny: events of another program
type Row = Record<string, any>;

const claudeFiles = ["Read", "Glob", "Grep", "Edit", "Write"];
// A closed turn must not leave instructions for a later personal turn.
const instructionFiles = [
  "CLAUDE.md",
  "CLAUDE.local.md",
  "AGENTS.md",
  "AGENTS.override.md",
];
export function claudeTools(web?: WebServer) {
  // A server for reading pages takes the place of WebFetch; search stays.
  return [...claudeFiles, "WebSearch", ...(web ? [] : ["WebFetch"])];
}

/**
 * The limits of Claude Code: start from nothing and allow by name.
 *
 * --restricted      no tool that runs a command, file tools only in the folder
 *                   it starts in (links and `..` are followed first), and no
 *                   settings files of the member: no allow rules, hooks, plugins
 * --tools           the only built-in tools there are
 * dontAsk, none     what is not in --allowedTools is refused, nobody is asked
 * --strict-mcp-config  only the servers named here
 */
export function claudeArgs(
  options: AgentOptions,
  bridge: { command: string; args: string[] },
  session: { id: string; started: boolean; resumePath?: string },
  markdown = false,
  protectInstructions = false,
  schedule = false,
) {
  const { web, model } = options;
  const mcpServers = {
    // No sign-in in here: the bridge is `zack` itself and reads it as ever.
    zack: { type: "stdio", ...bridge, alwaysLoad: true },
    ...(web && { [web.name]: { type: "http", url: web.url } }),
  };
  const limits = options.ownSetup
    ? [
        "--setting-sources",
        "user,project,local",
        ...(options.permissionMode
          ? ["--permission-mode", options.permissionMode]
          : []),
        "--allowedTools",
        ["mcp__zack", ...(web ? [`mcp__${web.name}`] : [])].join(","),
        // These wait for something after the answer and hold the turn open.
        "--disallowedTools",
        [
          "Monitor",
          "ScheduleWakeup",
          "CronCreate",
          ...(schedule || options.approvals ? ["AskUserQuestion"] : []),
          // Only a host that answers makes Claude Code offer these.
          ...(options.approvals ? ["EnterPlanMode", "ExitPlanMode"] : []),
          ...(web ? ["WebFetch"] : []),
        ].join(","),
      ]
    : [
        "--restricted",
        "--setting-sources",
        "",
        "--settings",
        JSON.stringify({ disableAllHooks: true }),
        "--strict-mcp-config",
        options.commands ? "--safe-mode" : "--disable-slash-commands",
        "--permission-mode",
        "dontAsk",
        "--tools",
        claudeTools(web).join(","),
        ...(protectInstructions
          ? [
              "--disallowedTools",
              instructionFiles.map((name) => `Edit(./**/${name})`).join(","),
            ]
          : []),
        "--allowedTools",
        [
          "Read(./**)",
          "Edit(./**)",
          "WebSearch",
          ...(web ? [`mcp__${web.name}`] : ["WebFetch"]),
          "mcp__zack",
        ].join(","),
      ];
  return [
    "-p",
    "--output-format",
    "stream-json",
    "--verbose",
    ...limits,
    "--permission-prompts",
    ...(options.approvals
      ? ["host", "--permission-prompt-tool", "stdio"]
      : ["none"]),
    "--mcp-config",
    JSON.stringify({ mcpServers }),
    "--no-chrome",
    "--append-system-prompt",
    instruction(markdown, options.ownSetup, schedule, options.approvals),
    ...(schedule ? ["--no-session-persistence"] : []),
    ...(model ? ["--model", model] : []),
    ...(options.effort ? ["--effort", options.effort] : []),
    session.started ? "--resume" : "--session-id",
    session.started ? (session.resumePath ?? session.id) : session.id,
  ];
}
export const claudeEnv = (ownSetup = false) =>
  agentEnv(
    [
      "CLAUDE_CONFIG_DIR",
      "CLAUDE_CODE_OAUTH_TOKEN",
      "ANTHROPIC_API_KEY",
      "ANTHROPIC_AUTH_TOKEN",
      "ANTHROPIC_BASE_URL",
    ],
    ownSetup
      ? // Print mode does not end before its background shells do.
        { CLAUDE_CODE_DISABLE_BACKGROUND_TASKS: "1" }
      : {
          // Notes and rules it could write for itself are not read again.
          CLAUDE_CODE_DISABLE_AUTO_MEMORY: "1",
          CLAUDE_CODE_DISABLE_CLAUDE_MDS: "1",
          // `@/some/file` in a message stays text and brings no file along.
          CLAUDE_CODE_DISABLE_ATTACHMENTS: "1",
          CLAUDE_CODE_DISABLE_ARTIFACT: "1",
          ENABLE_CLAUDEAI_MCP_SERVERS: "false",
          ENABLE_TOOL_SEARCH: "false",
        },
  );

/** What Claude Code says it offers, against what we allowed. */
export function unexpectedTools(row: Row, web?: WebServer): string[] {
  const allowed = new Set(claudeTools(web));
  const prefixes = ["zack", ...(web ? [web.name] : [])].map(
    (name) => `mcp__${name}__`,
  );
  const tools: unknown[] = Array.isArray(row.tools) ? row.tools : ["(no list)"];
  return [
    ...tools
      .map(String)
      .filter(
        (tool) =>
          !allowed.has(tool) && !prefixes.some((p) => tool.startsWith(p)),
      ),
    ...(row.permissionMode === "dontAsk" ? [] : [`mode ${row.permissionMode}`]),
  ];
}

const noSession = /no conversation found/i;

export const limitReached =
  /rate[_ -]?limit|usage limit|limit reached|hit your .*limit|out of .*usage|\b429\b/i;
export const signedOut =
  /authentication[_ -](failed|error)|not (signed|logged) in|signed out|invalid api key|\/login\b|\b401\b/i;

// Other program output can quote the conversation.
export function failureDetail(code: number | null, output: string) {
  if (limitReached.test(output)) return `exit ${code}: limit reached`;
  if (signedOut.test(output)) return `exit ${code}: Not signed in`;
  return `exit ${code}`;
}

// Program diagnostics can quote the attachment, its name or the prompt.
function builtin(name: string, run: LineAgent["run"]): LineAgent {
  return {
    name,
    async run(input) {
      try {
        return await run(input);
      } catch (error) {
        if (
          error instanceof AgentFailed ||
          (!input.files && !input.privateChat)
        )
          throw error;
        throw new AgentFailed("listener.notStarted");
      }
    },
  };
}

export async function claudeAgent(options: AgentOptions): Promise<LineAgent> {
  const bridge = await bridgeCommand();
  const choices = claudeChoices(options.model);
  const once = async (input: RunInput) => {
    const ownSetup = options.ownSetup === true && input.privateChat === true;
    const command =
      options.commands &&
      input.command &&
      !input.followUps &&
      !input.files &&
      claudeCommand(input.prompt);
    const approve =
      ownSetup && !command && !input.schedule ? input.onPermission : undefined;
    const args = claudeArgs(
      {
        ...options,
        commands: command,
        ownSetup,
        approvals: !!approve,
        ...picked(choices, options, input, true),
      },
      bridge,
      input.session,
      input.markdown,
      options.ownSetup,
      input.schedule,
    );
    // Disabling slash commands would also remove personal skills.
    const literal = (text: string) =>
      ownSetup && !command && text.trimStart().startsWith("/")
        ? `${slashPrefix}${text}`
        : text;
    const closed = new AbortController();
    const pending = new Map<string, () => void>();
    const answers: string[] = [];
    let feeding: Promise<void> | undefined;
    // Ask this process before sending a command, even on its first turn.
    const lookup =
      ownSetup &&
      !command &&
      !input.schedule &&
      !input.followUps &&
      !input.files?.inputs.length &&
      input.ownCommand?.startsWith("/")
        ? crypto.randomUUID()
        : undefined;
    function message(content: string, taken?: () => void, offered = false) {
      const uuid = crypto.randomUUID();
      if (taken) pending.set(uuid, taken);
      return `${JSON.stringify({
        type: "user",
        uuid,
        message: {
          role: "user",
          content: offered ? content : literal(content),
        },
      })}\n`;
    }
    const draft =
      input.onLive && !input.schedule && !input.files?.inputs.length
        ? claudeDraft(input.onLive)
        : undefined;
    if (draft) args.push("--include-partial-messages");
    if (input.followUps || lookup || approve)
      args.push("--input-format", "stream-json", "--replay-user-messages");
    let denied = false;
    let wrongMode = false;
    let compacted = false;
    let result: Row | undefined;
    let extra: string[] = [];
    let began = false;
    let saved = Promise.resolve();
    const ended = await runProgram(
      options.program,
      args,
      {
        cwd: input.cwd ?? options.folder,
        beforeInput: input.beforeInput,
        ownSetup,
        env: { ...claudeEnv(ownSetup), ...input.env },
        input: lookup
          ? `${JSON.stringify({
              type: "control_request",
              request_id: lookup,
              request: { subtype: "initialize" },
            })}\n`
          : input.followUps || approve
            ? message(input.prompt, input.onReplay)
            : literal(input.prompt),
        keepOpen: !!input.followUps || !!lookup || !!approve,
        signal: input.signal,
      },
      (child, stop) => {
        const pipe = child.stdin;
        const write = (prompt: string, taken: () => void) => {
          if (!pipe?.writable || closed.signal.aborted || input.signal.aborted)
            return false;
          pipe.write(message(prompt, taken));
          return true;
        };
        pipe?.once("error", () => closed.abort());
        child.once("exit", () => closed.abort());
        const permission =
          approve &&
          claudePermissions(
            approve,
            (row) => {
              if (pipe?.writable) pipe.write(`${JSON.stringify(row)}\n`);
            },
            AbortSignal.any([closed.signal, input.signal]),
          );
        jsonLines(child, input, (row) => {
          if (permission?.(row)) return;
          if (
            lookup &&
            row.type === "control_response" &&
            row.response?.request_id === lookup &&
            pipe?.writable
          ) {
            const text = input.ownCommand;
            const offered =
              text &&
              row.response.subtype === "success" &&
              offeredCommand(text, row.response.response?.commands);
            pipe.write(
              offered ? message(text, undefined, true) : message(input.prompt),
            );
            if (!approve) pipe.end();
            return;
          }
          input.usage?.claude(row, !input.session.started);
          if (
            command &&
            row.type === "system" &&
            row.subtype === "compact_boundary"
          )
            compacted = true;
          if (row.type === "result") {
            // EOF drains messages that arrived just before the result.
            if ((input.followUps || approve) && !closed.signal.aborted) {
              closed.abort();
              pipe?.end();
            }
            if (
              ownSetup &&
              Array.isArray(row.permission_denials) &&
              row.permission_denials.length
            ) {
              denied = true;
              input.onDenied?.();
            }
            result = row;
            return;
          }
          if (began && row.type === "user" && row.isReplay === true) {
            const taken = pending.get(row.uuid);
            if (!taken) return;
            pending.delete(row.uuid);
            taken();
            // A late addition can get another answer in the same process.
            if (result?.is_error === false) {
              answers.push(String(result.result ?? ""));
              result = undefined;
              input.onAnswered?.(answers.filter(Boolean).join("\n\n"));
            }
            return;
          }
          if (row.type === "system" && row.subtype === "init") {
            // It says so before it thinks: a version that gives more ends here.
            if (ownSetup && options.permissionMode) {
              const mode = (name: unknown) =>
                name === "manual" ? "default" : name;
              if (mode(row.permissionMode) !== mode(options.permissionMode)) {
                wrongMode = true;
                stop();
                return true;
              }
            }
            if (!ownSetup) extra = unexpectedTools(row, options.web);
            if (extra.length) {
              stop();
              return true;
            }
            if (began) return;
            began = true;
            saved = input.onSession(input.session.id);
            if (!closed.signal.aborted)
              feeding = input.followUps?.(write, closed.signal);
          } else if (began && !result) {
            if (!input.files?.inputs.length) draft?.(row);
            if (input.onSaid)
              for (const text of claudeText(row)) {
                if (input.signal.aborted) return;
                input.onSaid(text);
              }
            if (input.onStep) show(input, claudeSteps(row));
          }
        });
      },
    ).finally(async () => {
      closed.abort();
      await feeding;
    });
    await saved;
    if (wrongMode) throw new AgentFailed("listener.permissionMode");
    if (extra.length)
      throw new AgentFailed(
        "listener.moreTools",
        extra.length === 1 && extra[0] === "Bash"
          ? "not allowed: Bash"
          : `not allowed: ${extra.length} unexpected`,
      );
    // Auto and plan can return a successful answer with is_error and exit 1
    // after a denial. Other error results can contain program diagnostics.
    if (denied && (ended.code !== 0 || result?.is_error || !input.onDenied)) {
      if (
        began &&
        input.onDenied &&
        (result?.subtype === "success" || result?.is_error === false) &&
        typeof result.result === "string"
      )
        return [...answers, result.result].filter(Boolean).join("\n\n");
      throw new AgentFailed(
        approve ? "listener.notAllowed" : "listener.permissionDenied",
      );
    }
    if (
      began &&
      ended.code !== 0 &&
      result?.is_error === false &&
      result.result
    )
      input.onAnswered?.(
        [...answers, result.result].filter(Boolean).join("\n\n"),
      );
    // A replay after the result need not have a result of its own.
    if (
      began &&
      ended.code === 0 &&
      (result ? result.is_error === false : answers.length > 0)
    )
      return [
        ...answers,
        String(
          result?.result ||
            (compacted
              ? t(input.language ?? defaultLanguage, "listener.compacted")
              : ""),
        ),
      ]
        .filter(Boolean)
        .join("\n\n");
    const detail = `${ended.stderr}\n${result?.is_error ? (result.result ?? result.errors ?? result.subtype) : ""}`;
    // An interrupted first start can leave a file before its init event.
    const lost =
      !began &&
      (input.session.started
        ? noSession.test(detail)
        : detail.includes(`Session ID ${input.session.id} is already in use`));
    return { lost, code: ended.code, detail };
  };
  const agent = builtin("Claude Code", async (input) => {
    const answer = await once(input);
    if (typeof answer === "string") return answer;
    if (answer.lost) throw new AgentFailed("listener.codexLost");
    throw new AgentFailed(
      "listener.claudeFailed",
      failureDetail(answer.code, answer.detail),
    );
  });
  return {
    ...agent,
    ownSetup: options.ownSetup,
    choices,
    commands: options.commands ? claudeCommands : undefined,
    followUps: true,
  };
}

/** The flags these limits need; an older Claude Code lacks some. */
export async function requireClaudeLimits(program: string) {
  let help = "";
  await runProgram(
    program,
    ["--help"],
    {
      cwd: homedir(),
      env: claudeEnv(),
      input: "",
      signal: AbortSignal.timeout(30_000),
    },
    (child) =>
      child.stdout?.setEncoding("utf8").on("data", (chunk: string) => {
        help += chunk;
      }),
  ).catch(() => undefined);
  const missing = [
    "--restricted",
    "--strict-mcp-config",
    "--setting-sources",
    "--permission-prompts",
    "--tools",
  ].filter((flag) => !help.includes(flag));
  if (missing.length)
    throw new Usage(
      `${program} does not offer ${missing.join(", ")}, which zack line needs to limit the agent. Update Claude Code (2.1.259 or later).`,
    );
  return help.includes("--safe-mode");
}

/**
 * Codex with the nearest limits it has. Its shell runs in Codex's own sandbox:
 * files only in the folder, no network. That relies on a beta of Codex, and
 * Codex does not report its tools, so nothing here can check them.
 */
export function codexArgs(
  options: AgentOptions,
  bridge: { command: string; args: string[] },
  session: { id: string; started: boolean },
  images: readonly string[] = [],
  markdown = false,
  settings: string[] = [],
  protectInstructions = false,
) {
  const set = (key: string, value: unknown) => [
    "-c",
    `${key}=${JSON.stringify(value)}`,
  ];
  const off = (
    "apps browser_use browser_use_external computer_use in_app_browser hooks " +
    "image_generation multi_agent plugins remote_plugin memories view_image"
  ).split(" ");
  // Codex accepts read-only exceptions for exact paths, including absent files.
  // Its shell could also leave hooks or servers for Claude Code in this folder.
  const protectedPaths = protectInstructions
    ? [...instructionFiles, ".claude", ".mcp.json"]
        .map((name) => `,${JSON.stringify(join(options.folder, name))}="read"`)
        .join("")
    : "";
  return [
    "exec",
    ...(options.ownSetup ? [] : ["--web-search", "live"]),
    // Without --cd, resume restores the old working directory.
    ...(session.started ? ["--cd", ".", "resume"] : []),
    // Fresh exec accepts a list, resume takes one file per flag. End the
    // list with another option before the session id and the stdin marker.
    ...images.flatMap((path) => {
      if (!/^turn-[0-9a-f-]{36}\/in\/(0[1-9]|10)\.(jpg|png)$/.test(path))
        throw new AgentFailed("listener.codexFailed");
      return ["--image", path];
    }),
    "--json",
    "--skip-git-repo-check",
    ...settings,
    ...(options.ownSetup
      ? []
      : [
          "--ignore-user-config",
          "--ignore-rules",
          ...off.flatMap((name) => ["--disable", name]),
          ...set("approval_policy", "never"),
          ...set("default_permissions", "line"),
          ...set("permissions.line.extends", ":workspace"),
          "-c",
          `permissions.line.filesystem={":root"="deny",":minimal"="read",":tmpdir"="deny",":slash_tmp"="deny"${protectedPaths}}`,
          ...set("permissions.line.network.enabled", false),
          // Its shell gets no API key: by itself Codex would pass them on.
          ...set("shell_environment_policy.inherit", "core"),
          ...set("shell_environment_policy.ignore_default_excludes", false),
          ...set("project_doc_max_bytes", 0),
          "-c",
          `projects={${JSON.stringify(options.folder)}={trust_level="untrusted"}}`,
          ...set("developer_instructions", instruction(markdown)),
        ]),
    ...set("mcp_servers.zack.command", bridge.command),
    ...set("mcp_servers.zack.args", bridge.args),
    ...set("mcp_servers.zack.default_tools_approval_mode", "approve"),
    ...(options.web
      ? [
          ...set(`mcp_servers.${options.web.name}.url`, options.web.url),
          ...set(
            `mcp_servers.${options.web.name}.default_tools_approval_mode`,
            "approve",
          ),
        ]
      : []),
    ...(options.model ? ["--model", options.model] : []),
    ...(options.effort ? ["--effort", options.effort] : []),
    ...(session.started ? [session.id] : []),
    "-",
  ];
}

export async function codexAgent(options: AgentOptions): Promise<LineAgent> {
  const bridge = await bridgeCommand();
  const choices = await codexChoices(
    options.program,
    options.folder,
    agentEnv(["CODEX_HOME"], {}),
    options.model,
  );
  const agent = builtin("Codex", async (input) => {
    const ownSetup = options.ownSetup === true && input.privateChat === true;
    const pick = picked(choices, options, input);
    const folder = input.project ?? options.folder;
    const settings = await codexSettings(
      folder,
      ownSetup,
      input.session.started,
      input.signal,
    );
    let answer = "";
    let failed = "";
    let completed = false;
    let began = false;
    const shown = new Set<string>();
    let saved = Promise.resolve();
    const ended = await runProgram(
      options.program,
      codexArgs(
        { ...options, folder, ownSetup, ...pick },
        bridge,
        input.session,
        input.files?.images,
        input.markdown,
        settings,
        options.ownSetup,
      ),
      {
        cwd: input.cwd ?? options.folder,
        beforeInput: input.beforeInput,
        ownSetup,
        env: {
          ...agentEnv(["CODEX_HOME", "CODEX_API_KEY", "OPENAI_API_KEY"], {}),
          ...input.env,
        },
        // Keep the person's developer_instructions intact.
        input: ownSetup
          ? `${instruction(!!input.markdown, true)}\n\n${input.prompt}`
          : input.prompt,
        signal: input.signal,
      },
      (child) =>
        jsonLines(child, input, (row) => {
          input.usage?.codex(row, pick.model);
          if (
            input.onLive &&
            !input.schedule &&
            !input.files?.inputs.length &&
            (row.type === "item.updated" || row.type === "item.completed") &&
            row.item?.phase !== "commentary"
          ) {
            const text = codexText(row.item);
            if (text) input.onLive(draftText(text));
          }
          if (
            row.type === "thread.started" &&
            typeof row.thread_id === "string"
          ) {
            began = true;
            saved = input.onSession(row.thread_id);
          } else if (row.type === "item.completed") {
            const text = codexText(row.item);
            if (text !== undefined) {
              answer = text;
              if (text.length <= answerLimit) input.onSaid?.(text);
            }
          } else if (
            row.type === "turn.failed" &&
            typeof row.error?.message === "string"
          ) {
            failed = row.error.message || "failed";
            return true;
          } else if (row.type === "turn.completed") {
            completed = true;
            return true;
          }
          if (!input.onStep) return;
          // Some tools first give their arguments on completion. Show each once.
          const id = row.item?.id;
          if (row.type === "item.completed" && shown.delete(id)) return;
          const steps = codexSteps(row);
          if (
            row.type === "item.started" &&
            steps.length &&
            typeof id === "string" &&
            id.length <= 128 &&
            shown.size < 128
          )
            shown.add(id);
          show(input, steps);
        }),
    );
    await saved;
    if (ended.code === 0 && !failed) return answer;
    if (completed && answer) input.onAnswered?.(answer);
    if (!began && /no rollout found/i.test(ended.stderr))
      throw new AgentFailed(
        "listener.codexLost",
        "Codex does not know the conversation",
      );
    throw new AgentFailed(
      "listener.codexFailed",
      failureDetail(ended.code, `${ended.stderr}\n${failed}`),
    );
  });
  return { ...agent, ownSetup: options.ownSetup, choices };
}

/** Any program: text on standard input, answer on standard output. */
export function execAgent(command: string, folder: string): LineAgent {
  return {
    name: "The program",
    async run(input) {
      if (input.files) throw new AgentFailed("listener.programFailed");
      let answer = "";
      let tooLong = false;
      await input.onSession(input.session.id);
      const ended = await runProgram(
        command,
        [],
        {
          cwd: folder,
          env: { ...process.env, ...input.env },
          input: input.prompt,
          signal: input.signal,
          shell: true,
          showErrors: true,
        },
        (child, stop) =>
          child.stdout?.setEncoding("utf8").on("data", (chunk: string) => {
            answer += chunk;
            if (answer.length <= answerLimit) return;
            tooLong = true;
            answer = "";
            stop();
          }),
      );
      if (tooLong)
        throw new AgentFailed(
          "listener.tooMuchText",
          `more than ${answerLimit} characters`,
        );
      if (ended.code === 0) return answer;
      throw new AgentFailed("listener.programFailed", `exit ${ended.code}`);
    },
  };
}

/** The built-in agents have the sign-in in Zack's own store, not in reach. */
export async function requireSavedSignIn() {
  const { token } = await getConfig();
  if (token && token === process.env.ZACK_TOKEN)
    throw new Usage(
      "zack line does not hand ZACK_TOKEN to an AI program. Unset it and connect the agent with zack connect, or save its token with zack login --token.",
    );
}
