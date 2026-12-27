import { realpath, stat } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  getConfig,
  getCredentials,
  RemoteError,
  readJson,
  readProfile,
  recheckSignIn,
} from "./client.ts";
import { Usage } from "./commands.ts";
import { mkdir } from "./home-fs.ts";
import {
  agentFolder,
  claudeAgent,
  codexAgent,
  execAgent,
  findProgram,
  type LineAgent,
  requireClaudeLimits,
  requireSavedSignIn,
} from "./line-agents.ts";
import { claudeChores } from "./line-chores.ts";
import { converterCommand } from "./line-convert.ts";
import { groupClaude } from "./line-group-claude.ts";
import { runLine } from "./line-listener.ts";
import {
  installLine,
  lineService,
  serviceProgram,
  uninstallLine,
} from "./line-service.ts";
import {
  defaultFolder,
  LineStore,
  lineHome,
  listenerAlive,
  lockLine,
  type SavedLine,
} from "./line-state.ts";

export const lineUsage = `Usage:
  zack line --agent claude [--model <name>] [--web <name>=<url>]
  zack line --agent codex --allow-broader-permissions
  zack line --exec '<program>'
  zack line install <the same flags>     (starts it with your computer)
  zack line uninstall | zack line status [--json]

Waits for messages of this agent's person and answers in order in each thread.
It answers missed messages at startup and lists those older than 24 hours.
In each thread, /new starts a new conversation and /stop ends its running answer.

  --agent claude   Claude Code with its own sign-in. By default it may
                   use everything in Zack that this agent may, read the web,
                   and read and write in its own folder. It has no shell and
                   no other folder, and your own Claude settings, hooks,
                   plugins and MCP servers do not count.
  --agent codex    Codex keeps a shell. By default, Codex itself confines the
                   shell to the folder with a beta feature. The listener cannot
                   verify this. Codex needs --allow-broader-permissions.
                   Even with your settings off, Codex reads global AGENTS.md.
  --own-setup      Use your settings, skills, MCP servers and shell for your
                   linked private Telegram chat. With Claude Code this includes
                   your private schedules. Groups and webhooks never use it.
                   Off by default. Whoever controls that account or
                   runs the Zack server or its bot can run commands on this
                   computer. In an untrusted folder, read-only Codex cannot
                   send files or ask button questions.
                   A detached Claude shell command such as nohup can keep
                   running after the answer. Stopping the service ends it.
  --permission-mode <mode>  Override your Claude Code mode with --own-setup.
                   Modes: manual (alias default), acceptEdits, plan, dontAsk, auto,
                   bypassPermissions. Otherwise your settings decide.
                   Requests for human approval are refused without --approvals.
  --approvals      With Claude Code and --own-setup: ask in your private chat
                   before a tool that your settings neither allow nor refuse.
                   Allow is for that one call. After 5 minutes without an
                   answer it is refused. Off by default.
  --exec <program> Any program, run in a shell with your own rights. Message on
                   standard input, answer on standard output. ZACK_LINE_SESSION
                   names the conversation and changes with /new. The answer
                   does not wait for what the program leaves running.
  --folder <path>  The agent's own folder. Default: ~/zack-line/<profile>
                   For --agent: a new or an empty one, or the one it had.
  --projects <folder>  Allow choosing its immediate subfolders, including
                   existing files and Claude Code conversations there.
  --no-groups      Turn off group answers, schedules and webhooks.
                   Claude Code uses a separate folder and session per group
                   topic, with file tools and web search only. Two group turns
                   can run alongside your private threads.
  --no-own-sessions  Hide Claude Code conversations started outside this line.
  --minutes <n>    Longest time for one answer. Default: 15
  --parallel <n>   Threads to run at once with --agent. Default: 3, maximum: 8
  --web <name>=<url>  An MCP server for reading web pages, instead of the
                   agent's own page reader. All its tools are allowed. The
                   address shows in the process list: no password in it.
  --program <path> Where claude or codex is, if it is not found
  --convert <command>  Convert kept documents to Markdown without a shell.
  --no-inbox       Remove received files after the turn instead of keeping them.
                   Keeping files requires a disk that supports hard links in
                   the work folder.
  --no-follow-ups  Answer later messages in separate turns with Claude Code.
  --no-chores      Skip background work with Claude Code on this computer.
                   With --agent claude it runs even without Telegram.
  --take           Take the place of another zack line of this agent`;

const valued = [
  "agent",
  "exec",
  "folder",
  "projects",
  "convert",
  "minutes",
  "parallel",
  "model",
  "web",
  "program",
  "permission-mode",
] as const;
type Valued = (typeof valued)[number];

export function parseLineArgs(args: string[]) {
  const flags: Partial<Record<Valued, string>> = {};
  const switches = new Set<string>();
  const words: string[] = [];
  for (let i = 0; i < args.length; i += 1) {
    const [name, inline] = args[i].startsWith("--")
      ? args[i].slice(2).split(/=(.*)/s, 2)
      : ["", undefined];
    if (valued.includes(name as Valued)) {
      const value = inline ?? args[++i];
      if (!value) throw new Usage(`--${name} needs a value.\n${lineUsage}`);
      flags[name as Valued] = value;
    } else if (
      [
        "take",
        "own-setup",
        "approvals",
        "json",
        "no-chores",
        "no-own-sessions",
        "no-groups",
        "no-follow-ups",
        "no-inbox",
        "allow-broader-permissions",
      ].includes(name) &&
      inline === undefined
    )
      switches.add(name);
    else if (args[i].startsWith("-"))
      throw new Usage(`Unknown flag ${args[i]}.\n${lineUsage}`);
    else words.push(args[i]);
  }
  return { flags, switches, words };
}

type Parsed = ReturnType<typeof parseLineArgs>;

function checked({ flags, switches }: Parsed) {
  if (!!flags.agent === !!flags.exec)
    throw new Usage(`Give either --agent or --exec.\n${lineUsage}`);
  if (flags.agent && !["claude", "codex"].includes(flags.agent))
    throw new Usage("--agent is claude or codex. Use --exec for others.");
  if (flags.exec && (flags.projects || switches.has("no-own-sessions")))
    throw new Usage("--projects and --no-own-sessions belong to --agent.");
  if (flags.exec && (flags.web || flags.model || flags.program))
    throw new Usage("--web, --model and --program belong to --agent.");
  const ownSetup = switches.has("own-setup");
  if (ownSetup && flags.exec)
    throw new Usage("--own-setup belongs to --agent.");
  if (switches.has("approvals") && (!ownSetup || flags.agent !== "claude"))
    throw new Usage("--approvals needs --agent claude --own-setup.");
  const permissionMode = flags["permission-mode"];
  if (permissionMode) {
    if (!ownSetup || flags.agent !== "claude")
      throw new Usage("--permission-mode needs --agent claude --own-setup.");
    if (
      ![
        "manual",
        "default",
        "acceptEdits",
        "plan",
        "dontAsk",
        "auto",
        "bypassPermissions",
      ].includes(permissionMode)
    )
      throw new Usage(
        "Unknown Claude Code permission mode. See zack line --help.",
      );
  }
  if (flags.agent === "codex" && !switches.has("allow-broader-permissions"))
    throw new Usage(
      "Codex keeps a shell. Its limits depend on Codex and your settings. If you accept that, add --allow-broader-permissions.",
    );
  const minutes = Number(flags.minutes ?? 15);
  if (!Number.isInteger(minutes) || minutes < 1 || minutes > 240)
    throw new Usage("--minutes is a whole number from 1 to 240.");
  const parallel = Number(flags.parallel ?? 3);
  if (!Number.isInteger(parallel) || parallel < 1 || parallel > 8)
    throw new Usage("--parallel is a whole number from 1 to 8.");
  let web: { name: string; url: string } | undefined;
  if (flags.web) {
    const [, name, url] = /^([a-z][a-z0-9-]{0,30})=(.+)$/.exec(flags.web) ?? [];
    const address = url ? URL.parse(url) : null;
    if (
      !name ||
      name === "zack" ||
      !address ||
      !["http:", "https:"].includes(address.protocol) ||
      address.username ||
      address.password
    )
      throw new Usage(
        "--web is <name>=<url>, for example --web reader=https://reader.example.com/mcp. The name has small letters, digits and hyphens and is not zack.",
      );
    web = { name, url };
  }
  return {
    minutes,
    parallel,
    ownSetup,
    permissionMode,
    web,
    folder: resolve(flags.folder ?? defaultFolder()),
  };
}

async function prepare(parsed: Parsed) {
  const { flags } = parsed;
  const {
    minutes,
    parallel,
    ownSetup,
    permissionMode,
    web,
    folder: wanted,
  } = checked(parsed);
  if (flags.convert) flags.convert = await converterCommand(flags.convert);
  if (flags.exec) {
    await mkdir(wanted, { recursive: true, mode: 0o700 });
    const folder = await realpath(wanted);
    const agent: LineAgent = execAgent(flags.exec, folder);
    return { agent, minutes, parallel: 1, folder, program: undefined };
  }
  await requireSavedSignIn();
  const folder = await agentFolder(wanted, lineHome());
  const name = flags.agent as "claude" | "codex";
  const program = await findProgram(flags.program ?? name);
  const commands = name === "claude" && (await requireClaudeLimits(program));
  const make = name === "claude" ? claudeAgent : codexAgent;
  const agent = await make({
    folder,
    program,
    model: flags.model,
    ownSetup,
    permissionMode,
    web,
    commands,
  });
  let projects: string | undefined;
  if (flags.projects) {
    projects = await realpath(flags.projects).catch(() => undefined);
    if (
      !projects ||
      !(await stat(projects).catch(() => undefined))?.isDirectory()
    )
      throw new Usage("--projects needs an existing folder.");
  }
  return { agent, minutes, parallel, folder, program, projects };
}

/** The flags again, with the paths as they were found. */
function serviceFlags(
  { flags, switches }: Parsed,
  found: { folder: string; program?: string; projects?: string },
) {
  const all = {
    ...flags,
    projects: found.projects,
    folder: found.folder,
    program: found.program,
  };
  return [
    ...valued.flatMap((name) => {
      const value = all[name];
      return value ? [`--${name}=${value}`] : [];
    }),
    ...(switches.has("own-setup") ? ["--own-setup"] : []),
    ...(switches.has("approvals") ? ["--approvals"] : []),
    ...(switches.has("no-own-sessions") ? ["--no-own-sessions"] : []),
    ...(switches.has("no-groups") ? ["--no-groups"] : []),
    ...(switches.has("no-chores") ? ["--no-chores"] : []),
    ...(switches.has("no-inbox") ? ["--no-inbox"] : []),
    ...(switches.has("no-follow-ups") ? ["--no-follow-ups"] : []),
    ...(switches.has("allow-broader-permissions")
      ? ["--allow-broader-permissions"]
      : []),
  ];
}

async function status(json: boolean) {
  const home = lineHome();
  const saved: SavedLine | null = await readJson(join(home, "state.json"));
  const last = (await readJson(join(home, "status.json"))) ?? {};
  const running = await listenerAlive(home);
  const data = {
    running,
    connected: running && last.connected === true,
    service: await lineService(),
    agent: last.agent ?? null,
    person: last.person ?? null,
    program: last.program ?? null,
    waiting: (saved?.queue?.length ?? 0) + (saved?.threadQueue?.length ?? 0),
    unsent: (saved?.outbox?.length ?? 0) + (saved?.threadOutbox?.length ?? 0),
  };
  if (json) return JSON.stringify({ ok: true, data });
  return [
    data.running
      ? `Listening: ${data.connected ? "yes" : "running, but not connected to Zack right now"}`
      : "Listening: no",
    `Service: ${data.service}`,
    ...(data.agent
      ? [`Agent: @${data.agent} for @${data.person}, with ${data.program}`]
      : []),
    `Messages to answer: ${data.waiting}. Parts of answers to send: ${data.unsent}.`,
  ].join("\n");
}

export async function runLineCommand(
  args: string[],
  json: boolean,
  untilStopped: (run: (signal: AbortSignal) => Promise<void>) => Promise<void>,
) {
  const parsed = parseLineArgs(args);
  const [action, ...more] = parsed.words;
  if (more.length) throw new Usage(lineUsage);
  if (action === "status")
    return console.log(await status(json || parsed.switches.has("json")));
  if (action === "uninstall") return console.log(await uninstallLine());
  if (action !== undefined && action !== "install") throw new Usage(lineUsage);

  if (action === "install") {
    const { url, connected } = await getConfig(null);
    if (
      !url ||
      process.env.ZACK_TOKEN ||
      process.env.ZACK_TOKEN_FILE ||
      process.env.ZACK_URL ||
      (!connected && !(await readProfile()).token)
    )
      throw new Usage(
        "The service uses the saved sign-in of this agent. Run zack connect, and unset ZACK_URL, ZACK_TOKEN and ZACK_TOKEN_FILE.",
      );
    const found = await prepare(parsed);
    const program = await serviceProgram(serviceFlags(parsed, found));
    const { text } = await installLine(program, [
      ...(found.program ? [found.program] : []),
      process.execPath,
    ]);
    return console.log(`${text}\nThe agent's folder: ${found.folder}`);
  }

  checked(parsed);
  const home = lineHome();
  // First of all: a second one must not write over what the first one keeps.
  const unlock = await lockLine(home);
  if (!unlock)
    throw new RemoteError(
      "conflict",
      "zack line is already running on this computer for this profile.",
      "See zack line status.",
    );
  const log = (line: string) => console.error(`zack line: ${line}`);
  try {
    const { agent, minutes, parallel, folder, program, projects } =
      await prepare(parsed);
    const store = await LineStore.open(home);
    if (agent.ownSetup)
      log(
        `own setup on for private Telegram chats (${agent.name}, ${parsed.flags["permission-mode"] ?? "your settings"}${parsed.switches.has("approvals") ? ", with approvals" : ""}). Whoever controls the linked account can run commands on this computer.`,
      );
    else log("the agent folder is ready. Own setup off.");
    await untilStopped((signal) =>
      runLine({
        store,
        home,
        folder: parsed.flags.exec ? undefined : folder,
        agent,
        projects,
        ownSessions: !parsed.switches.has("no-own-sessions"),
        draftProgram: parsed.flags.agent === "claude" ? program : undefined,
        groups:
          parsed.flags.agent === "claude" &&
          program &&
          !parsed.switches.has("no-groups")
            ? (config) => groupClaude(program, config)
            : undefined,
        minutes,
        parallel,
        chores:
          parsed.flags.agent === "claude" &&
          program &&
          !parsed.switches.has("no-chores")
            ? claudeChores(program)
            : undefined,
        take: parsed.switches.has("take"),
        convert: parsed.flags.convert,
        inbox: !parsed.switches.has("no-inbox"),
        followUps: !parsed.switches.has("no-follow-ups"),
        approvals: parsed.switches.has("approvals"),
        credentials: () => getCredentials(),
        recheck: recheckSignIn,
        signal,
        log,
      }),
    );
  } finally {
    await unlock();
  }
}
