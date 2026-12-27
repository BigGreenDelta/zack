import { execFile } from "node:child_process";
import { readFile, realpath } from "node:fs/promises";
import { homedir } from "node:os";
import { delimiter, dirname, isAbsolute, join } from "node:path";
import { promisify } from "node:util";
import { profile } from "./client.ts";
import { Usage } from "./commands.ts";
import { mkdir, rm, writeFile } from "./home-fs.ts";
import { linuxServiceEnv } from "./runner-service.ts";

const exec = promisify(execFile);
export const lineUnit = () => `zack-line-${profile()}.service`;
const unitPath = () =>
  join(
    process.env.XDG_CONFIG_HOME || join(homedir(), ".config"),
    "systemd",
    "user",
    lineUnit(),
  );
const quoted = (value: string) => JSON.stringify(value.replaceAll("%", "%%"));
const reason = (error: unknown) =>
  String((error as { stderr?: string }).stderr || error).trim();
const systemctl = async (...args: string[]) =>
  exec("systemctl", ["--user", ...args], { env: await linuxServiceEnv() });

/** The command the service runs, with full paths. */
export async function serviceProgram(args: string[]) {
  return [
    process.execPath,
    await realpath(process.argv[1]),
    "--profile",
    profile(),
    "line",
    ...args,
  ];
}

const proxies = "HTTP_PROXY HTTPS_PROXY http_proxy https_proxy".split(" ");
/** The service's file is no place for a password. */
const secretProxies = (env = process.env) =>
  proxies.filter((name) => env[name]?.includes("@"));

/**
 * The service does not read the member's shell settings: it gets the folders
 * where programs are now, with those of `zack` and the agent's program first.
 */
export function serviceEnv(
  programs: string[],
  env = process.env,
  ownSetup = false,
) {
  const path = [
    ...programs.filter(isAbsolute).map((program) => dirname(program)),
    ...(env.PATH ?? "").split(delimiter).filter(isAbsolute),
  ];
  const kept = [
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    ...(ownSetup ? ["SHELL"] : []),
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "NODE_EXTRA_CA_CERTS",
    "NODE_USE_ENV_PROXY",
    "NO_PROXY",
    "no_proxy",
    ...proxies.filter((name) => !secretProxies(env).includes(name)),
  ].flatMap((name) => (env[name] ? [[name, env[name]]] : []));
  return {
    PATH: [...new Set(path)].join(delimiter),
    ...Object.fromEntries(kept),
  } as Record<string, string>;
}

export function unitText(program: string[], env: Record<string, string>) {
  return [
    "[Unit]",
    "Description=Zack line: messages and optional background chores",
    "StartLimitIntervalSec=0",
    "[Service]",
    "Type=simple",
    "UMask=0077",
    "Restart=on-failure",
    "RestartSec=10",
    // Wrong flags, a lost sign-in, another listener: a person has to act.
    "RestartPreventExitStatus=2 3 4 5",
    "KillMode=control-group",
    "TimeoutStopSec=15",
    ...Object.entries(env).map(
      ([name, value]) => `Environment=${quoted(`${name}=${value}`)}`,
    ),
    `ExecStart=:${program.map(quoted).join(" ")}`,
    "[Install]",
    "WantedBy=default.target",
    "",
  ].join("\n");
}

const shown = (word: string) =>
  /^[\w@%+=:,./\\-]+$/.test(word) ? word : `"${word.replaceAll('"', '\\"')}"`;
/** Windows and macOS: what to do by hand. */
export function printedSteps(program: string[], platform = process.platform) {
  const line = program.map(shown).join(" ");
  if (platform === "win32")
    return [
      "zack line has no service of its own on Windows. To start it when you sign in:",
      "1. Open Task Scheduler and choose Create Task.",
      `2. General: name it "Zack line ${profile()}" and keep "Run only when user is logged on".`,
      "3. Triggers: New, At log on, your own user.",
      "4. Actions: New, Start a program. Program:",
      `   ${shown(program[0])}`,
      "   Arguments:",
      `   ${program.slice(1).map(shown).join(" ")}`,
      '5. Settings: turn off "Stop the task if it runs longer than".',
      'To remove it, delete the task. "zack line status" shows whether it listens.',
    ].join("\n");
  const plist = `~/Library/LaunchAgents/com.zack.line.${profile()}.plist`;
  const xml = (text: string) =>
    text.replaceAll("&", "&amp;").replaceAll("<", "&lt;");
  return [
    "zack line has no service of its own here. On macOS, to start it when you sign in:",
    `1. Save this as ${plist}:`,
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<plist version="1.0"><dict>',
    `<key>Label</key><string>com.zack.line.${profile()}</string>`,
    `<key>ProgramArguments</key><array>${program.map((word) => `<string>${xml(word)}</string>`).join("")}</array>`,
    `<key>EnvironmentVariables</key><dict>${Object.entries(
      serviceEnv([], process.env, program.includes("--own-setup")),
    )
      .map(([k, v]) => `<key>${k}</key><string>${xml(v)}</string>`)
      .join("")}</dict>`,
    "<key>RunAtLoad</key><true/>",
    "</dict></plist>",
    `2. Run: launchctl bootstrap gui/$(id -u) ${plist}`,
    `To remove it: launchctl bootout gui/$(id -u) ${plist}, then delete the file.`,
    `Elsewhere, have your system run: ${line}`,
  ].join("\n");
}

export async function installLine(program: string[], programs: string[]) {
  if (process.platform !== "linux")
    return { installed: false, text: printedSteps(program) };
  const path = unitPath();
  await mkdir(dirname(path), { recursive: true });
  await writeFile(
    path,
    unitText(
      program,
      serviceEnv(programs, process.env, program.includes("--own-setup")),
    ),
    {
      mode: 0o600,
    },
  );
  try {
    await systemctl("daemon-reload");
    await systemctl("enable", lineUnit());
    await systemctl("restart", lineUnit());
  } catch (error) {
    throw new Usage(
      `Wrote ${path}, but systemd did not start it: ${reason(error)}`,
    );
  }
  return {
    installed: true,
    text: [
      `Installed and started ${lineUnit()}. It starts when you sign in to this computer.`,
      `Log: journalctl --user -u ${lineUnit()} -f`,
      "To keep it running without anybody signed in: loginctl enable-linger",
      ...secretProxies().map(
        (name) =>
          `Not taken over, because it holds a password: ${name}. Set it with systemctl --user edit ${lineUnit()}`,
      ),
    ].join("\n"),
  };
}

export async function uninstallLine() {
  const path = unitPath();
  if ((await readFile(path, "utf8").catch(() => null)) === null)
    return process.platform === "linux"
      ? "No zack line service is installed."
      : "Nothing was installed by zack line. Remove what you set up by hand.";
  const failed = await systemctl("disable", "--now", lineUnit()).then(
    () => undefined,
    reason,
  );
  await rm(path, { force: true });
  await systemctl("daemon-reload").catch(() => undefined);
  if (failed !== undefined)
    throw new Usage(
      `Removed ${path}, but systemd did not stop the service: ${failed}\nzack line status shows whether it still listens. If so: systemctl --user stop ${lineUnit()}`,
    );
  return `Stopped and removed ${lineUnit()}. The agent's folder and its place stay.`;
}

export async function lineService() {
  if ((await readFile(unitPath(), "utf8").catch(() => null)) === null)
    return "not installed";
  return systemctl("is-active", lineUnit()).then(
    ({ stdout }) => stdout.trim(),
    (error) => String(error.stdout ?? "").trim() || "unknown",
  );
}
