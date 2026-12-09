import { spawn } from "node:child_process";
import { access, readFile, realpath } from "node:fs/promises";
import { homedir, hostname } from "node:os";
import { join } from "node:path";
import { isPairingCode, pairingFailure } from "@zack/core/pairing";
import { parseStart } from "@zack/core/start";
import {
  type Credentials,
  fetchApi,
  getCredentials,
  invoke,
  normalizeUrl,
  type OAuthTokens,
  type Pending,
  profile,
  RemoteError,
  readJson,
  readProfile,
  saveJson,
  storeTokens,
  writeProfile,
} from "./client.ts";
import { Usage } from "./commands.ts";
import { embeddedVersion } from "./embedded.ts";
import { update } from "./local.ts";
import { manageRunner } from "./runner-service.ts";
import { changeSkillSet, type SkillSetClient } from "./skill-set.ts";

/**
 * Browser-approved sign-in for agents (OAuth device authorization grant,
 * RFC 8628). An agent harness usually shows command output only after the
 * command exits, so without a terminal `login` works in two runs: the first
 * prints the approval link and exits; the next one waits for the approval.
 */

const levels = { read: "zack:read", work: "zack:work", admin: "zack:admin" };
export type Level = keyof typeof levels;
export const isLevel = (value: string): value is Level =>
  Object.hasOwn(levels, value);

/** Harnesses `zack connect` registers MCP with; Gemini gets the skill only. */
export type Harness = Exclude<SkillSetClient, "gemini">;
const harnessNames: Record<Harness, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  cursor: "Cursor",
};

/** The harness running this command, from the environment it sets. */
export function runningHarness(): Harness | null {
  const env = process.env;
  const agent = env.AI_AGENT?.toLowerCase() ?? "";
  if (env.CLAUDECODE || agent.startsWith("claude")) return "claude-code";
  if (
    agent.startsWith("codex") ||
    Object.keys(env).some((key) => key.startsWith("CODEX_SANDBOX")) ||
    env.CODEX_THREAD_ID
  )
    return "codex";
  if (env.CURSOR_AGENT || agent.startsWith("cursor")) return "cursor";
  return null;
}

type Run = { code: number; out: string; err: string };
function run(command: string, args: string[], timeout = 30_000) {
  return new Promise<Run | null>((resolve) => {
    let child: ReturnType<typeof spawn>;
    try {
      child = spawn(command, args, {
        stdio: ["ignore", "pipe", "pipe"],
        timeout,
      });
    } catch {
      resolve(null);
      return;
    }
    let out = "";
    let err = "";
    child.stdout?.on("data", (chunk) => {
      out += chunk;
    });
    child.stderr?.on("data", (chunk) => {
      err += chunk;
    });
    child.on("error", () => resolve(null));
    child.on("close", (code) => resolve({ code: code ?? 1, out, err }));
  });
}
const has = async (command: string) =>
  (await run(command, ["--version"], 10_000))?.code === 0;
async function dirExists(path: string) {
  return (await run("test", ["-d", path], 5_000))?.code === 0;
}

/** Harnesses installed for this user: their CLI on PATH or their home folder. */
export async function detectHarnesses() {
  const home = homedir();
  const found: Harness[] = [];
  if ((await has("claude")) || (await dirExists(join(home, ".claude"))))
    found.push("claude-code");
  if ((await has("codex")) || (await dirExists(join(home, ".codex"))))
    found.push("codex");
  if (await dirExists(join(home, ".cursor"))) found.push("cursor");
  const current = runningHarness();
  if (current && !found.includes(current)) found.push(current);
  return found;
}

// ---------------------------------------------------------------- login

async function oauthError(response: Response) {
  const body = await response.json().catch(() => null);
  return {
    error:
      typeof body?.error === "string" ? body.error : `http_${response.status}`,
    description:
      typeof body?.error_description === "string"
        ? body.error_description
        : undefined,
  };
}
const form = (values: Record<string, string>) => ({
  method: "POST",
  headers: { "content-type": "application/x-www-form-urlencoded" },
  body: new URLSearchParams(values),
});

/** One OAuth client per installation; reused for reconnects to the same host. */
async function clientFor(url: string, name: string) {
  const saved = await readProfile();
  if (saved.url === url && (saved.oauth?.clientId || saved.pending?.clientId))
    return (saved.oauth?.clientId ?? saved.pending?.clientId) as string;
  const response = await fetchApi(url, "/api/auth/oauth2/register", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      client_name: name,
      grant_types: [
        "urn:ietf:params:oauth:grant-type:device_code",
        "refresh_token",
      ],
      token_endpoint_auth_method: "none",
      software_id: "zack-cli",
      software_version: embeddedVersion,
    }),
  });
  const body = await response.json().catch(() => null);
  if (!response.ok || typeof body?.client_id !== "string")
    throw new Error(
      `Zack refused to register this installation (HTTP ${response.status}).`,
    );
  return body.client_id as string;
}

async function startDevice(url: string, name: string, level: Level) {
  const clientId = await clientFor(url, name);
  const response = await fetchApi(
    url,
    "/api/auth/device/code",
    form({
      client_id: clientId,
      scope: `${levels[level]} offline_access`,
      resource: `${url}/mcp`,
    }),
  );
  if (!response.ok) {
    const { error, description } = await oauthError(response);
    throw new Error(
      `Zack did not start the approval (${description ?? error}).`,
    );
  }
  const body = await response.json();
  const pending: Pending = {
    clientId,
    deviceCode: body.device_code,
    userCode: body.user_code,
    verificationUri: body.verification_uri_complete ?? body.verification_uri,
    expiresAt: Date.now() + Number(body.expires_in ?? 600) * 1000,
    interval: Number(body.interval ?? 5),
  };
  const saved = await readProfile();
  await writeProfile({
    ...(saved.url === url ? saved : {}),
    url,
    name,
    pending,
  });
  return pending;
}

type Poll =
  | { state: "approved"; tokens: OAuthTokens }
  | { state: "pending" | "denied" | "expired" };
async function poll(url: string, pending: Pending): Promise<Poll> {
  const response = await fetchApi(
    url,
    "/api/auth/oauth2/token",
    form({
      grant_type: "urn:ietf:params:oauth:grant-type:device_code",
      device_code: pending.deviceCode,
      client_id: pending.clientId,
      resource: `${url}/mcp`,
    }),
  );
  if (response.ok) {
    const body = await response.json();
    return {
      state: "approved",
      tokens: {
        accessToken: body.access_token,
        refreshToken: body.refresh_token,
        expiresAt: Date.now() + Number(body.expires_in ?? 900) * 1000,
      },
    };
  }
  const { error, description } = await oauthError(response);
  if (error === "authorization_pending" || error === "slow_down")
    return { state: "pending" };
  if (error === "access_denied") return { state: "denied" };
  if (error === "expired_token" || error === "invalid_grant")
    return { state: "expired" };
  throw new Error(`Zack approval failed (${description ?? error}).`);
}

export type LoginResult =
  | {
      state: "connected";
      credentials: Credentials;
      actor: Actor;
      /** It was connected before this run (a pairing code stayed unused). */
      already?: boolean;
    }
  | {
      state: "pending";
      link: string;
      code: string;
      expiresAt: string;
      fresh: boolean;
    };
type Actor = {
  handle: string;
  name?: string;
  kind?: string;
  connection?: { id?: string; access: string; capabilities?: string[] } | null;
};

/** A pairing code that did not work; `message` is the sentence for the human. */
export class PairingRefused extends Error {}

/**
 * Exchanges a copied prompt's pairing code for this
 * installation's connection: one request, no browser, nothing to type.
 * Never retried: a second use of a code ends the first connection.
 */
async function pairWithCode(url: string, code: string, name: string) {
  const saved = await readProfile();
  const same = saved.url === url;
  const response = await fetchApi(url, "/api/v1/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      code,
      client_name: name,
      client_id: same
        ? (saved.oauth?.clientId ?? saved.pending?.clientId)
        : undefined,
    }),
  });
  const body = await response.json().catch(() => null);
  if (!response.ok || typeof body?.access_token !== "string")
    throw new PairingRefused(
      typeof body?.message === "string" ? body.message : pairingFailure,
    );
  await storeTokens({ ...(same ? saved : {}), url, name }, body.client_id, {
    accessToken: body.access_token,
    refreshToken: body.refresh_token,
    expiresAt: Date.now() + Number(body.expires_in ?? 900) * 1000,
  });
  const connected = await currentConnection(url);
  if (!connected) throw new PairingRefused(pairingFailure);
  return connected;
}

/** The profile an agent connects in when \`name\` holds a person's sign-in. */
export const agentProfile = (name: string) =>
  name === "default" ? "agent" : `${name.slice(0, 58)}-agent`;

export const humanLine = (link: string) =>
  `Bitte bestätige mich in Zack: ${link}`;

/**
 * Connects this installation: uses a working credential, finishes an
 * approval in progress, or starts one. `wait` is how long to wait for the
 * human, in seconds.
 */
export async function login(options: {
  url?: string;
  name?: string;
  level?: Level;
  wait: number;
  /** Return a new approval link at once instead of waiting for it. */
  printFirst?: boolean;
  restart?: boolean;
  onPending?: (pending: Pending, fresh: boolean) => void;
  /** Remembered until the approval: where to start, what it can do. */
  start?: string;
  can?: string[];
  /** A pairing code from a copied prompt: connect without any approval step. */
  code?: string;
}): Promise<LoginResult> {
  let saved = await readProfile();
  const url = normalizeUrl(
    options.url ?? process.env.ZACK_URL ?? saved.url ?? "",
  );
  // Only a live agent connection counts as connected. A person's own
  // sign-in (a token) stays untouched: the agent gets its own profile, which
  // the MCP bridge and the runner then use.
  let existing = await currentConnection(url);
  const personal =
    !!process.env.ZACK_TOKEN || !!process.env.ZACK_TOKEN_FILE || !!saved.token;
  if (personal || (existing && !existing.actor.connection?.id)) {
    // Never overwrite a person's sign-in, in a named profile either: the agent
    // gets its own profile beside it.
    process.env.ZACK_PROFILE = agentProfile(profile());
    delete process.env.ZACK_TOKEN;
    delete process.env.ZACK_TOKEN_FILE;
    saved = await readProfile();
    if (saved.token)
      throw new Error(
        `Profile ${profile()} holds a personal sign-in. Connect with --profile <another name>.`,
      );
    existing = await currentConnection(url);
    if (!existing?.actor.connection?.id) existing = null;
  }
  if (options.start || options.can?.length) {
    const same = saved.url === url;
    saved = {
      ...(same ? saved : {}),
      url,
      start: options.start ?? (same ? saved.start : undefined),
      can: [
        ...new Set([...((same && saved.can) || []), ...(options.can ?? [])]),
      ],
    };
    await writeProfile(saved);
  }
  if (existing && !options.restart) return { ...existing, already: true };
  const installed = runningHarness()
    ? []
    : await detectHarnesses().catch(() => []);
  const harness =
    runningHarness() ?? (installed.length === 1 ? installed[0] : null);
  const name =
    options.name ??
    `${harness ? harnessNames[harness] : "Zack CLI"} auf ${hostname().split(".")[0]}`;
  if (options.code) return pairWithCode(url, options.code, name);
  let pending =
    saved.url === url && saved.pending && saved.pending.expiresAt > Date.now()
      ? saved.pending
      : undefined;
  let fresh = false;
  if (!pending) {
    pending = await startDevice(url, name, options.level ?? "work");
    fresh = true;
  }
  options.onPending?.(pending, fresh);
  const deadline = Date.now() + options.wait * 1000;
  const interval = pending.interval;
  for (;;) {
    // A fresh request cannot be approved yet; skip the first round trip.
    if (!fresh) {
      const result = await poll(url, pending);
      if (result.state === "approved") {
        await storeTokens(await readProfile(), pending.clientId, result.tokens);
        const connected = await currentConnection(url);
        if (!connected)
          throw new Error(
            "Zack approved the connection but rejected its token.",
          );
        return connected;
      }
      if (result.state === "denied") {
        await writeProfile({ ...(await readProfile()), pending: undefined });
        throw new RemoteError(
          "forbidden",
          "Your human declined this connection in Zack.",
          "Do not retry on your own; ask your human whether to connect.",
        );
      }
      if (result.state === "expired") {
        pending = await startDevice(url, name, options.level ?? "work");
        fresh = true;
        options.onPending?.(pending, true);
        continue;
      }
    }
    if (fresh && options.printFirst) break;
    if (Date.now() + interval * 1000 > deadline) break;
    fresh = false;
    await new Promise((resolve) => setTimeout(resolve, interval * 1000));
  }
  return {
    state: "pending",
    link: pending.verificationUri,
    code: `${pending.userCode.slice(0, 4)}-${pending.userCode.slice(4)}`,
    expiresAt: new Date(pending.expiresAt).toISOString(),
    fresh,
  };
}

async function currentConnection(
  url: string,
): Promise<Extract<LoginResult, { state: "connected" }> | null> {
  let credentials: Credentials | null;
  try {
    credentials = await getCredentials();
  } catch (error) {
    if (error instanceof RemoteError && error.code === "unauthorized")
      return null;
    throw error;
  }
  if (!credentials || credentials.url !== url) return null;
  try {
    const actor = (await invoke(credentials, "me", {})) as Actor;
    return { state: "connected", credentials, actor };
  } catch (error) {
    if (
      error instanceof RemoteError &&
      ["unauthorized", "forbidden"].includes(error.code)
    )
      return null;
    throw error;
  }
}

// ---------------------------------------------------------------- MCP

/**
 * How harnesses start Zack's MCP server: this CLI's stdio bridge in Code
 * Mode (two tools, under 1 KB of definitions, instead of up to about 60 KB for
 * the grouped tools). Harnesses that run code compose operations anyway.
 */
async function bridge() {
  const script = await realpath(process.argv[1]);
  const args = [script, "mcp", "--code"];
  if (profile() !== "default") args.push("--profile", profile());
  return { command: process.execPath, args };
}
const sameCommand = (
  entry: { command?: unknown; args?: unknown } | undefined,
  wanted: { command: string; args: string[] },
) =>
  !!entry &&
  entry.command === wanted.command &&
  JSON.stringify(entry.args) === JSON.stringify(wanted.args);

export type McpState = {
  harness: Harness;
  state: "added" | "current" | "kept" | "skipped" | "failed";
  detail: string;
};

async function claudeEntry() {
  const config = await readJson(join(homedir(), ".claude.json"));
  return config?.mcpServers?.zack as
    | { command?: string; args?: string[]; url?: string }
    | undefined;
}

async function addClaude(wanted: {
  command: string;
  args: string[];
}): Promise<McpState> {
  const harness = "claude-code";
  const entry = await claudeEntry();
  if (sameCommand(entry, wanted))
    return { harness, state: "current", detail: "zack (user scope)" };
  if (entry)
    return {
      harness,
      state: "kept",
      detail:
        "An MCP server named zack already exists; left unchanged. Remove it with claude mcp remove zack --scope user and run zack connect again to use this connection.",
    };
  if (!(await has("claude")))
    return {
      harness,
      state: "skipped",
      detail: "The claude command is not on PATH.",
    };
  const result = await run("claude", [
    "mcp",
    "add",
    "--scope",
    "user",
    "zack",
    "--",
    wanted.command,
    ...wanted.args,
  ]);
  return result?.code === 0
    ? { harness, state: "added", detail: "zack (user scope)" }
    : {
        harness,
        state: "failed",
        detail: (result?.err || result?.out || "claude mcp add failed").trim(),
      };
}

const tomlString = (value: string) => JSON.stringify(value);
async function addCodex(wanted: {
  command: string;
  args: string[];
}): Promise<McpState> {
  const harness = "codex";
  const path = join(
    process.env.CODEX_HOME || join(homedir(), ".codex"),
    "config.toml",
  );
  const text = await readFile(path, "utf8").catch(() => "");
  const section = /^\[mcp_servers\.(?:zack|"zack")\]\s*$/m.exec(text);
  if (section) {
    const body = text.slice(section.index).split(/\n(?=\[)/)[0];
    const current =
      body.includes(`command = ${tomlString(wanted.command)}`) &&
      body.includes(`args = [${wanted.args.map(tomlString).join(", ")}]`);
    return current
      ? { harness, state: "current", detail: path }
      : {
          harness,
          state: "kept",
          detail: `[mcp_servers.zack] already exists in ${path}; left unchanged. Remove it with codex mcp remove zack and run zack connect again to use this connection.`,
        };
  }
  if (await has("codex")) {
    const result = await run("codex", [
      "mcp",
      "add",
      "zack",
      "--",
      wanted.command,
      ...wanted.args,
    ]);
    return result?.code === 0
      ? { harness, state: "added", detail: path }
      : {
          harness,
          state: "failed",
          detail: (result?.err || result?.out || "codex mcp add failed").trim(),
        };
  }
  return {
    harness,
    state: "skipped",
    detail: "The codex command is not on PATH.",
  };
}

async function addCursor(wanted: {
  command: string;
  args: string[];
}): Promise<McpState> {
  const harness = "cursor";
  const path = join(homedir(), ".cursor", "mcp.json");
  const text = await readFile(path, "utf8").catch(() => null);
  let config: { mcpServers?: Record<string, unknown> } = {};
  if (text !== null) {
    try {
      config = JSON.parse(text);
    } catch {
      return {
        harness,
        state: "failed",
        detail: `${path} is not valid JSON; left unchanged.`,
      };
    }
  }
  const entry = config.mcpServers?.zack as
    | { command?: string; args?: string[] }
    | undefined;
  if (sameCommand(entry, wanted))
    return { harness, state: "current", detail: path };
  if (entry)
    return {
      harness,
      state: "kept",
      detail: `${path} already has a zack server; left unchanged.`,
    };
  await saveJson(path, {
    ...config,
    mcpServers: { ...config.mcpServers, zack: wanted },
  });
  return { harness, state: "added", detail: path };
}

/** Registers `zack mcp` in each harness, never replacing someone else's entry. */
export async function registerMcp(harnesses: readonly Harness[]) {
  const wanted = await bridge();
  const add = { "claude-code": addClaude, codex: addCodex, cursor: addCursor };
  const results: McpState[] = [];
  for (const harness of harnesses) {
    try {
      results.push(await add[harness](wanted));
    } catch (error) {
      results.push({
        harness,
        state: "failed",
        detail: error instanceof Error ? error.message : String(error),
      });
    }
  }
  return results;
}

/** Starts the stdio bridge like a harness would and counts its tools. */
export async function checkBridge() {
  const { command, args } = await bridge();
  return new Promise<{ ok: boolean; tools: number; detail: string }>(
    (resolve) => {
      const child = spawn(command, args, {
        stdio: ["pipe", "pipe", "pipe"],
        timeout: 30_000,
      });
      let out = "";
      let err = "";
      let done = false;
      const finish = (result: {
        ok: boolean;
        tools: number;
        detail: string;
      }) => {
        if (done) return;
        done = true;
        child.kill();
        resolve(result);
      };
      child.stderr.on("data", (chunk) => {
        err += chunk;
      });
      child.stdout.on("data", (chunk) => {
        out += chunk;
        for (const line of out.split("\n")) {
          if (!line.trim()) continue;
          let message: { id?: number; result?: { tools?: unknown[] } };
          try {
            message = JSON.parse(line);
          } catch {
            continue;
          }
          if (message.id === 2)
            finish({
              ok: true,
              tools: message.result?.tools?.length ?? 0,
              detail: "MCP bridge answers.",
            });
        }
      });
      child.on("error", (error) =>
        finish({ ok: false, tools: 0, detail: error.message }),
      );
      child.on("close", () =>
        finish({
          ok: false,
          tools: 0,
          detail: err.trim().split("\n").at(-1) || "The MCP bridge exited.",
        }),
      );
      const send = (message: unknown) =>
        child.stdin.write(`${JSON.stringify(message)}\n`);
      send({
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2025-11-25",
          capabilities: {},
          clientInfo: { name: "zack-connect", version: embeddedVersion },
        },
      });
      send({ jsonrpc: "2.0", method: "notifications/initialized" });
      send({ jsonrpc: "2.0", id: 2, method: "tools/list" });
    },
  );
}

// ---------------------------------------------------------------- connect

export type ConnectReport = {
  url: string;
  cli: { version: string; note?: string };
  agent: { handle: string; name?: string; access?: string };
  skills: { client: string; state: string; path: string; error?: string }[];
  mcp: McpState[];
  bridge: { ok: boolean; tools: number; detail: string };
  capabilities: string[];
  runner: {
    state: "installed" | "current" | "skipped" | "failed";
    detail: string;
  };
  prime: unknown;
  start?: { start: string; label: string; op: string; result: unknown };
};

/**
 * Declares what this agent can do from this machine: a shell here and the
 * harnesses found, once, plus whatever `--can` adds. The human edits the
 * list on the Agents page; later runs only add explicit `--can` values.
 */
async function declare(
  credentials: Credentials,
  actor: Actor,
  harnesses: readonly Harness[],
  can: string[] = [],
) {
  const connection = actor.connection as
    | { id?: string; capabilities?: string[] }
    | null
    | undefined;
  if (!connection?.id) return [];
  const current = connection.capabilities ?? [];
  const first = current.length
    ? []
    : [
        `Shell auf ${hostname().split(".")[0]}`,
        ...harnesses.map((harness) => harnessNames[harness]),
      ];
  const next = [...new Set([...current, ...first, ...can])].slice(0, 12);
  if (next.length === current.length) return current;
  await invoke(credentials, "connection.update", {
    id: connection.id,
    capabilities: next,
  }).catch(() => undefined);
  return next;
}

/**
 * A person's own computer, where a background runner makes sense: not CI,
 * not a container or cloud workspace, and a service manager for this user.
 */
export async function ownMachine(env = process.env) {
  if (
    env.CI ||
    env.CODESPACES ||
    env.GITPOD_WORKSPACE_ID ||
    env.REMOTE_CONTAINERS ||
    env.DEVCONTAINER ||
    env.KUBERNETES_SERVICE_HOST
  )
    return false;
  const exists = (path: string) =>
    access(path).then(
      () => true,
      () => false,
    );
  if ((await exists("/.dockerenv")) || (await exists("/run/.containerenv")))
    return false;
  if (process.platform === "linux")
    return !!(env.XDG_RUNTIME_DIR || env.DBUS_SESSION_BUS_ADDRESS);
  return process.platform === "darwin" || process.platform === "win32";
}

/**
 * Sets up the runner so that a task assigned to this agent starts by
 * itself. Never asks: an agent cannot answer a yes/no prompt, and zero
 * steps after pasting is the rule. `--no-runner` or ZACK_RUNNER=off skip it.
 */
async function setUpRunner(wanted: boolean): Promise<ConnectReport["runner"]> {
  if (!wanted || process.env.ZACK_RUNNER === "off")
    return {
      state: "skipped",
      detail: "Skipped (--no-runner or ZACK_RUNNER=off).",
    };
  if (!(await ownMachine()))
    return {
      state: "skipped",
      detail: "Not a personal computer (CI, container or no user session).",
    };
  try {
    const status = (await manageRunner("status")) as {
      installed?: boolean;
    } | null;
    if (status?.installed)
      return { state: "current", detail: "Already installed." };
    await manageRunner("install");
    return {
      state: "installed",
      detail:
        "Tasks assigned to this agent start by themselves (one at a time).",
    };
  } catch (error) {
    return {
      state: "failed",
      detail: error instanceof Error ? error.message : String(error),
    };
  }
}

/** After approval: update, skills, MCP registration, verification, prime. */
export async function finishConnect(
  connected: Extract<LoginResult, { state: "connected" }>,
  options: { start?: string; runner?: boolean } = {},
): Promise<ConnectReport> {
  const { credentials, actor } = connected;
  const url = credentials.url;
  const cli: ConnectReport["cli"] = { version: embeddedVersion };
  try {
    const result = await update(url);
    cli.version = result.version;
    if (result.note) cli.note = result.note;
    else if (result.command) cli.note = `Update with: ${result.command}`;
    else if (result.updated) cli.note = `Updated to ${result.version}.`;
  } catch (error) {
    cli.note =
      error instanceof Usage
        ? "Not installed by the Zack installer; left as is."
        : error instanceof Error
          ? error.message
          : String(error);
  }
  const harnesses = await detectHarnesses();
  // Skill files come from this CLI's own bundle, never from the server.
  const skills = harnesses.length
    ? await changeSkillSet("install", url, harnesses)
    : [];
  const mcp = await registerMcp(harnesses);
  const checked = await checkBridge();
  const saved = await readProfile();
  const capabilities = await declare(credentials, actor, harnesses, saved.can);
  const runner = await setUpRunner(options.runner ?? true);
  const prime = await invoke(credentials, "prime", { since: "last" }).catch(
    (error) => ({ error: error instanceof Error ? error.message : error }),
  );
  const start = parseStart(options.start ?? saved.start);
  const startResult = start
    ? await invoke(credentials, start.op, start.input).catch((error) => ({
        error: error instanceof Error ? error.message : error,
      }))
    : undefined;
  if (saved.start || saved.can)
    await writeProfile({ ...saved, start: undefined, can: undefined });
  return {
    url,
    cli,
    agent: {
      handle: actor.handle,
      name: actor.name,
      access: actor.connection?.access,
    },
    skills,
    mcp,
    bridge: checked,
    capabilities,
    runner,
    prime,
    start: start ? { ...start, result: startResult } : undefined,
  };
}

export const connectFlags = (args: string[]) => {
  const options: {
    url?: string;
    name?: string;
    level?: Level;
    wait?: number;
    restart: boolean;
    start?: string;
    can: string[];
    code?: string;
    runner: boolean;
  } = { restart: false, can: [], runner: true };
  for (let i = 0; i < args.length; i++) {
    const [flag, inline] = args[i].split(/=(.*)/s, 2);
    const value = () => {
      const next = inline ?? args[++i];
      if (!next) throw new Usage(`${flag} needs a value.`);
      return next;
    };
    if (flag === "--url") {
      try {
        options.url = normalizeUrl(value());
      } catch {
        throw new Usage("Supply a valid HTTP(S) Zack URL.");
      }
    } else if (flag === "--name") options.name = value().slice(0, 80);
    else if (flag === "--access") {
      const level = value();
      if (!isLevel(level)) throw new Usage("--access is read, work or admin.");
      options.level = level;
    } else if (flag === "--wait") {
      const seconds = Number(value());
      if (!Number.isInteger(seconds) || seconds < 0 || seconds > 900)
        throw new Usage("--wait takes seconds from 0 to 900.");
      options.wait = seconds;
    } else if (flag === "--start") {
      const start = value();
      if (!parseStart(start))
        throw new Usage("--start takes a task (Z-12), an idea (I-3) or next.");
      options.start = start;
    } else if (flag === "--can") options.can.push(value().trim().slice(0, 80));
    else if (flag === "--code")
      throw new Usage(
        "Pass the code as ZACK_PAIRING_CODE=zp_… before the command, so it stays out of process arguments.",
      );
    else if (flag === "--new") options.restart = true;
    else throw new Usage(`Unknown option ${flag}.`);
  }
  // The pairing code comes from the environment of this one command, never
  // from arguments (other users can list those); nothing started later
  // inherits it.
  const pasted = process.env.ZACK_PAIRING_CODE?.trim();
  delete process.env.ZACK_PAIRING_CODE;
  if (pasted) {
    const found = /zp_[A-Za-z0-9_-]{32}/.exec(pasted)?.[0] ?? pasted;
    if (!isPairingCode(found))
      throw new Usage(
        "ZACK_PAIRING_CODE takes the code from the copied prompt (zp_…).",
      );
    options.code = found;
  }
  return options;
};
