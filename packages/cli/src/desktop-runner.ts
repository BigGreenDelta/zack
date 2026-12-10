import { access, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { type Language, t } from "@zack/i18n";
import { command } from "./executor.ts";
import { builtInHarnesses, type Harness } from "./harness.ts";

export type DesktopConfig = {
  peekaboo: string;
  bridgeSocket: string;
  idleSeconds: number;
};
export type DesktopCheck = { ok: boolean; detail: string };
const detail = {
  bridge:
    "Open Peekaboo.app and check the bridge socket in the runner configuration.",
  display: "Allow Screen Recording for Peekaboo in Privacy & Security.",
  access:
    "Allow Accessibility for Peekaboo in Privacy & Security (Device Control and Data Access on newer macOS versions).",
  events:
    "Allow targeted keyboard input with `peekaboo permissions request event-synthesizing`.",
  console: "Sign in to your desktop session on the Mac.",
  paused: "Mac control is paused. Resume it with `zack runner desktop-resume`.",
};

export const desktopPausedPath = (root: string) => join(root, "desktop-paused");
export const desktopPaused = (root: string) =>
  access(desktopPausedPath(root)).then(
    () => true,
    () => false,
  );

export function desktopPermissions(json: string): DesktopCheck[] {
  try {
    const rows = JSON.parse(json).data?.permissions;
    if (!Array.isArray(rows)) throw new Error();
    const flags = [
      { name: /screen recording/i, message: detail.display },
      { name: /accessibility/i, message: detail.access },
      { name: /event synthesizing/i, message: detail.events },
    ];
    return flags.flatMap(({ name, message }) => {
      const row = rows.find(
        (item) => typeof item.name === "string" && name.test(item.name),
      );
      return row?.isGranted === true ? [] : [{ ok: false, detail: message }];
    });
  } catch {
    return [{ ok: false, detail: detail.bridge }];
  }
}

async function activeConsole() {
  const console = await stat("/dev/console").catch(() => null);
  return console?.uid !== undefined && console.uid === process.getuid?.();
}

export async function desktopChecks(
  config: DesktopConfig,
  root: string,
  signal?: AbortSignal,
): Promise<DesktopCheck[]> {
  if (process.platform !== "darwin" || !(await activeConsole()))
    return [{ ok: false, detail: detail.console }];
  const paused = await desktopPaused(root);
  const bridge = await command(
    config.peekaboo,
    ["permissions", "status", "--bridge-socket", config.bridgeSocket, "--json"],
    homedir(),
    signal
      ? AbortSignal.any([signal, AbortSignal.timeout(3500)])
      : AbortSignal.timeout(3500),
  ).catch(() => null);
  const checks = bridge?.stdout
    ? desktopPermissions(bridge.stdout)
    : [{ ok: false, detail: detail.bridge }];
  if (paused) checks.push({ ok: false, detail: detail.paused });
  return checks.length
    ? checks
    : [
        {
          ok: true,
          detail:
            "The Peekaboo bridge is ready. Zack sends targeted input in the background.",
        },
      ];
}

export function consoleUnlocked(registry: string) {
  return (
    registry.includes('"IOConsoleUsers"') &&
    !/"(?:CGSSessionScreenIsLocked|IOConsoleLocked)"\s*=\s*(?:Yes|true|1)\b/i.test(
      registry,
    )
  );
}

export async function desktopIdle(config: DesktopConfig, root: string) {
  if (
    process.platform !== "darwin" ||
    (await desktopPaused(root)) ||
    !(await activeConsole())
  )
    return false;
  const probe = (args: string[]) =>
    command("/usr/sbin/ioreg", args, root, AbortSignal.timeout(2000)).catch(
      () => null,
    );
  const [response, console] = await Promise.all([
    probe(["-r", "-c", "IOHIDSystem", "-d", "1", "-l"]),
    probe(["-n", "Root", "-d", "1", "-l"]),
  ]);
  const elapsed = Number(
    /"HIDIdleTime"\s*=\s*(\d+)/.exec(response?.stdout ?? "")?.[1],
  );
  return (
    elapsed >= config.idleSeconds * 1e9 &&
    console?.code === 0 &&
    consoleUnlocked(console.stdout) &&
    !(await desktopPaused(root)) &&
    (await activeConsole())
  );
}

export async function notifyDesktop(
  task: number,
  language: Language,
  root: string,
  signal: AbortSignal,
) {
  await command(
    "/usr/bin/osascript",
    [
      "-e",
      `display notification "${t(language, "connect.macNotification", { task: String(task) })}" with title "Zack"`,
    ],
    root,
    AbortSignal.any([signal, AbortSignal.timeout(2000)]),
  ).catch(() => undefined);
}

export function desktopHarnesses(
  config: DesktopConfig,
): Record<string, Harness> {
  const args = ["mcp", "serve", "--bridge-socket", config.bridgeSocket];
  const shellTools = ["see", "list", "click", "type", "press", "scroll"];
  const capability = {
    desktop: true,
    capabilities: ["computer-use", "signed-in-browser"],
  };
  const server = "mcp_servers.peekaboo";
  const codex = builtInHarnesses.codex;
  const flags = [
    "-c",
    `${server}.command=${JSON.stringify(config.peekaboo)}`,
    "-c",
    `${server}.args=${JSON.stringify(args)}`,
    "-c",
    `${server}.enabled_tools=${JSON.stringify(shellTools)}`,
    "-c",
    `${server}.required=true`,
  ];
  const addFlags = (template: string[]) =>
    template.flatMap((arg) => (arg === "{options}" ? [...flags, arg] : [arg]));
  const claude = builtInHarnesses.claude;
  const claudeFlags = [
    "-p",
    "--output-format",
    "json",
    "--json-schema",
    "{schema}",
    "--strict-mcp-config",
    "--mcp-config",
    JSON.stringify({
      mcpServers: { peekaboo: { command: config.peekaboo, args } },
    }),
    "--tools",
    "",
    "--permission-mode",
    "dontAsk",
    "--permission-prompts",
    "none",
    "--allowedTools",
    shellTools.map((tool) => `mcp__peekaboo__${tool}`).join(","),
    "--max-budget-usd",
    "5",
  ];
  return {
    "codex-desktop": {
      ...codex,
      ...capability,
      start: addFlags(codex.start),
      resume: addFlags(codex.resume ?? []),
    },
    "claude-desktop": {
      ...claude,
      ...capability,
      start: [...claudeFlags, "--session-id", "{run}"],
      resume: [...claudeFlags, "--resume", "{session}"],
    },
  };
}
