import { execFile, spawn } from "node:child_process";
import { mkdir, mkdtemp, realpath, rm, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { promisify } from "node:util";
import { findNodeAtLocation, parseTree } from "jsonc-parser";
import { parse as parseToml } from "smol-toml";
import { directory, profile } from "./client.ts";
import {
  ConfigChanged,
  type ConnectFiles,
  ledgerEntryPresent,
  readLocal,
} from "./connect-ledger.ts";
import { guardHomeWrite } from "./home-guard.ts";
import {
  antigravityHome,
  claudeHome,
  codexHome,
  cursorHome,
  eventName,
  geminiHome,
  type Harness,
  hookEvents,
} from "./hook-events.ts";
import { hookCommand, requestHookEntries } from "./hooks.ts";

export const hookPaths = {
  "claude-code": () => join(claudeHome(), "settings.json"),
  codex: () => join(codexHome(), "hooks.json"),
  gemini: () => join(geminiHome(), "settings.json"),
  antigravity: () => join(antigravityHome(), "hooks.json"),
  cursor: () => join(cursorHome(), "hooks.json"),
};

const mcpPaths = {
  "claude-code": () =>
    process.env.CLAUDE_CONFIG_DIR
      ? join(claudeHome(), ".claude.json")
      : join(homedir(), ".claude.json"),
  codex: () => join(codexHome(), "config.toml"),
  gemini: hookPaths.gemini,
  antigravity: () => join(antigravityHome(), "mcp_config.json"),
  cursor: () => join(cursorHome(), "mcp.json"),
};

export const skillRoot = (harness: Harness) => {
  if (harness === "claude-code") return join(claudeHome(), "skills");
  if (harness === "antigravity") return join(antigravityHome(), "skills");
  return join(homedir(), ".agents", "skills");
};

export async function instructionPath(harness: Harness) {
  if (harness === "claude-code") return join(claudeHome(), "CLAUDE.md");
  if (harness === "cursor") return join(cursorHome(), "rules", "zack.mdc");
  if (harness === "gemini") return join(geminiHome(), "GEMINI.md");
  if (harness === "antigravity") return join(homedir(), ".gemini", "GEMINI.md");
  const override = join(codexHome(), "AGENTS.override.md");
  return (await readLocal(override))?.trim()
    ? override
    : join(codexHome(), "AGENTS.md");
}

export async function bridgeCommand() {
  const script = await realpath(process.argv[1]);
  return {
    command: process.execPath,
    args: [script, "mcp", "--code", "--profile", profile()],
  };
}

const cursorPermissions = () => join(cursorHome(), "permissions.json");
export const cursorMcpAdvice = "Allow Zack once in Cursor.";
export async function cursorHasFileAllowlist() {
  const raw = await readLocal(cursorPermissions());
  const root = raw && parseTree(raw);
  return !!root && findNodeAtLocation(root, ["mcpAllowlist"])?.type === "array";
}

async function codexAddMcp(
  files: ConnectFiles,
  id: string,
  path: string,
  raw: string,
  wanted: Awaited<ReturnType<typeof bridgeCommand>>,
) {
  guardHomeWrite(path);
  await mkdir(directory, { recursive: true, mode: 0o700 });
  const staging = await mkdtemp(join(directory, "codex-mcp-"));
  try {
    const config = join(staging, "config.toml");
    await writeFile(config, raw, { mode: 0o600 });
    await promisify(execFile)(
      "codex",
      ["mcp", "add", "zack", "--", wanted.command, ...wanted.args],
      {
        env: { ...process.env, CODEX_HOME: staging },
        timeout: 5000,
      },
    );
    const updated = await readLocal(config);
    if (!updated)
      throw new Error("Codex did not produce an MCP configuration.");
    return await files.insertGeneratedToml(id, path, raw, updated);
  } finally {
    await rm(staging, { recursive: true, force: true });
  }
}

type McpState = {
  harness: Harness;
  state: "added" | "current" | "kept" | "failed";
  detail: string;
};
export async function installMcp(
  files: ConnectFiles,
  harness: Harness,
): Promise<McpState> {
  const path = mcpPaths[harness]();
  try {
    const wanted = await bridgeCommand();
    const id = `${harness} MCP`;
    let state: McpState["state"];
    if (harness === "codex") {
      const raw = (await readLocal(path)) ?? "";
      const current = (
        parseToml(raw) as { mcp_servers?: { zack?: typeof wanted } }
      ).mcp_servers?.zack;
      if (
        current?.command === wanted.command &&
        JSON.stringify(current.args) === JSON.stringify(wanted.args)
      ) {
        state = "current";
      } else {
        const stanza = `\n\n# zack connect: MCP\n[mcp_servers.zack]\ncommand = ${JSON.stringify(wanted.command)}\nargs = ${JSON.stringify(wanted.args)}\n`;
        if (current && !files.ledger.entries.some((entry) => entry.id === id))
          state = "kept";
        else {
          let appendable = !current || raw.includes("# zack connect: MCP");
          if (!current) {
            try {
              parseToml(raw + stanza);
            } catch {
              appendable = false;
            }
          }
          state = appendable
            ? await files.insertText(
                id,
                path,
                stanza,
                false,
                raw.includes("# zack connect: MCP"),
              )
            : await codexAddMcp(files, id, path, raw, wanted);
        }
      }
    } else {
      const writeMcp = () =>
        files.json(
          id,
          path,
          ["mcpServers", "zack"],
          harness === "claude-code" ? { type: "stdio", ...wanted } : wanted,
        );
      try {
        state = await writeMcp();
      } catch (error) {
        if (harness !== "claude-code" || !(error instanceof ConfigChanged))
          throw error;
        state = await writeMcp();
      }
    }
    // Allow only the bridge just configured. A pre-existing server called
    // "zack" could be a different tool with its own permission requirements.
    const cursorAllow =
      harness === "cursor" && (await cursorHasFileAllowlist());
    if (state !== "kept" && cursorAllow)
      await files.json(
        "Cursor MCP allowlist",
        cursorPermissions(),
        ["mcpAllowlist"],
        "zack:*",
        true,
      );
    if (state !== "kept" && harness === "antigravity")
      await files.json(
        "Antigravity MCP allowlist",
        join(homedir(), ".gemini", "antigravity-cli", "settings.json"),
        ["permissions", "allow"],
        "mcp(zack/*)",
        true,
      );
    return {
      harness,
      state,
      detail:
        harness === "cursor" && !cursorAllow
          ? `${path}. ${cursorMcpAdvice}`
          : path,
    };
  } catch {
    return {
      harness,
      state: "failed",
      detail: `Could not update ${path}. Check the file syntax and permissions.${harness === "codex" ? " Use codex mcp add to register the Zack bridge." : ""}`,
    };
  }
}

type HookEntry = { event: string; id: string; group: object; command: string };

export function hookEntries(harness: Harness): HookEntry[] {
  const request = harness === "claude-code" ? "claude" : harness;
  const entries: HookEntry[] =
    request === "claude" || request === "codex" || request === "gemini"
      ? requestHookEntries(request, true).map(({ event, group }) => ({
          event,
          group,
          id: `request ${event}`,
          command: group.hooks[0].command,
        }))
      : [];
  for (const event of hookEvents) {
    const name = eventName(harness, event);
    if (!name) continue;
    const command = hookCommand([
      "hook",
      event,
      harness,
      "--profile",
      profile(),
    ]);
    const timeout = harness === "gemini" ? 5000 : 5;
    const model = { type: "command", timeout, command };
    const handler =
      harness === "gemini" ? { ...model, name: `zack-${event}` } : model;
    const matcher =
      event !== "session-start"
        ? undefined
        : harness === "claude-code"
          ? "startup|resume|clear|compact|fork"
          : harness === "codex"
            ? "startup|resume|clear|compact|fork"
            : undefined;
    const group =
      harness === "cursor"
        ? { ...model, ...(event === "stop" ? { loop_limit: 1 } : {}) }
        : { ...(matcher ? { matcher } : {}), hooks: [handler] };
    entries.push({ event: name, id: event, group, command });
    if (harness === "cursor" && event === "stop")
      entries.push({
        event: "afterFileEdit",
        id: "observe edit",
        group: model,
        command,
      });
  }
  return entries;
}

export async function installHooks(files: ConnectFiles, harness: Harness) {
  const path = hookPaths[harness]();
  const hooks = hookEntries(harness);
  if (harness === "cursor")
    await files.json("hook cursor version", path, ["version"], 1);
  if (harness === "antigravity")
    await files.json(
      "hook antigravity enabled",
      path,
      ["zack", "enabled"],
      true,
    );
  const scope = harness === "antigravity" ? "zack" : "hooks";
  const changed: string[] = [];
  for (const { event, group, id } of hooks) {
    const state = await files.json(
      `hook ${harness} ${id}`,
      path,
      [scope, event],
      group,
      true,
    );
    changed.push(state);
  }
  if (harness !== "codex")
    return changed.includes("kept") ? "changed locally" : "installed";
  const inspected = await codexHooks();
  const actual = await realpath(path).catch(() => path);
  const config = mcpPaths.codex();
  for (const { id, command } of hooks) {
    const hook = inspected.find(
      (row) => row.sourcePath === actual && row.command === command,
    );
    if (
      !hook ||
      hook.trustStatus === "trusted" ||
      !/^sha256:[a-f0-9]{64}$/.test(hook.currentHash)
    )
      continue;
    const recorded = files.ledger.entries.find(
      (entry) => entry.id === `hook codex ${id}` && entry.json,
    );
    if (!recorded || !(await ledgerEntryPresent(recorded))) continue;
    const toml = parseToml((await readLocal(config)) ?? "") as {
      hooks?: { state?: Record<string, unknown> };
    };
    const trustId = `hook codex trust ${id}`;
    if (
      toml.hooks?.state?.[hook.key] &&
      !files.ledger.entries.some((entry) => entry.id === trustId)
    )
      continue;
    await files.insertText(
      trustId,
      config,
      `\n\n# zack connect: trust\n[hooks.state.${JSON.stringify(hook.key)}]\ntrusted_hash = ${JSON.stringify(hook.currentHash)}\n`,
      false,
      true,
    );
  }
  return codexTrust(await codexHooks(), hooks, actual);
}

function codexTrust(
  configured: CodexHook[],
  hooks: ReturnType<typeof hookEntries>,
  path: string,
) {
  const active = configured.filter(
    (row) =>
      row.sourcePath === path && row.enabled && row.trustStatus === "trusted",
  );
  return hooks.every(({ command }) =>
    active.some((row) => row.command === command),
  )
    ? "installed and trusted"
    : "open /hooks in Codex to review or enable the Zack hooks";
}

export async function inspectCodexTrust(hooks: ReturnType<typeof hookEntries>) {
  const path = hookPaths.codex();
  return codexTrust(
    await codexHooks(),
    hooks,
    await realpath(path).catch(() => path),
  );
}

type CodexHook = {
  key: string;
  command: string;
  sourcePath: string;
  currentHash: string;
  trustStatus: string;
  enabled: boolean;
};
async function codexHooks(): Promise<CodexHook[]> {
  // Let Codex compute its own hash. Only user hooks from Zack's file and
  // with the exact command we installed are eligible for a trust entry.
  return new Promise((resolve) => {
    const child = spawn("codex", ["app-server"], {
      stdio: ["pipe", "pipe", "ignore"],
      timeout: 5000,
    });
    const output = createInterface({ input: child.stdout });
    let settled = false;
    const finish = (hooks: CodexHook[]) => {
      if (settled) return;
      settled = true;
      output.close();
      child.kill();
      resolve(hooks);
    };
    child.on("error", () => finish([]));
    child.on("close", () => finish([]));
    child.stdin.on("error", () => finish([]));
    output.on("line", (line) => {
      try {
        const reply = JSON.parse(line);
        if (reply.id === 2) finish(reply.result?.data?.[0]?.hooks ?? []);
      } catch {
        finish([]);
      }
    });
    const messages = [
      {
        id: 1,
        method: "initialize",
        params: {
          clientInfo: { name: "zack", version: "1" },
          capabilities: { experimentalApi: true },
        },
      },
      { method: "initialized" },
      { id: 2, method: "hooks/list", params: { cwds: [process.cwd()] } },
    ];
    child.stdin.write(
      `${messages.map((message) => JSON.stringify(message)).join("\n")}\n`,
    );
  });
}

export async function mcpPresent(harness: Harness) {
  const raw = await readLocal(mcpPaths[harness]());
  if (!raw) return false;
  if (harness === "codex")
    return !!(parseToml(raw) as { mcp_servers?: { zack?: unknown } })
      .mcp_servers?.zack;
  const { parse } = await import("jsonc-parser");
  return !!parse(raw)?.mcpServers?.zack;
}
