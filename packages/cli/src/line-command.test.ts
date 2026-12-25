import { type ChildProcess, spawn } from "node:child_process";
import {
  chmod,
  mkdir,
  mkdtemp,
  readFile,
  symlink,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { type Door, startDoor } from "../test/line-door.ts";

const main = fileURLToPath(new URL("./main.ts", import.meta.url));
const standIn = fileURLToPath(
  new URL("../test/claude-standin.mjs", import.meta.url),
);
let door: Door;
let home: string;
let children: ChildProcess[];

beforeEach(async () => {
  door = await startDoor();
  home = await mkdtemp(join(tmpdir(), "line-cli-"));
  children = [];
  await mkdir(join(home, ".config", "zack"), { recursive: true });
  await writeFile(
    join(home, ".config", "zack", "config.json"),
    JSON.stringify({ url: door.url, token: door.token }),
    { mode: 0o600 },
  );
  await mkdir(join(home, "bin"));
  await chmod(standIn, 0o755);
  await symlink(standIn, join(home, "bin", "claude"));
});
afterEach(async () => {
  for (const child of children) child.kill("SIGKILL");
  await door.stop();
});

/** The real command in a process of its own, with a home of its own. */
function zack(...args: string[]) {
  const child = spawn("bun", [main, ...args], {
    env: {
      PATH: `${join(home, "bin")}:${process.env.PATH}`,
      HOME: home,
      ZACK_KEYCHAIN: "off",
    },
  });
  children.push(child);
  let output = "";
  child.stdout.on("data", (chunk) => {
    output += chunk;
  });
  child.stderr.on("data", (chunk) => {
    output += chunk;
  });
  // Not "close": what a killed listener left behind still holds its pipes.
  const ended = new Promise<number | null>((resolve) =>
    child.once("exit", resolve),
  );
  return { child, ended, output: () => output };
}
const until = (check: () => unknown) =>
  vi.waitFor(() => expect(check()).toBeTruthy(), {
    timeout: 20_000,
    interval: 20,
  });

it("answers once across a kill in the middle of a run", async () => {
  const runs = join(home, "runs");
  // Hangs on its first run, answers on the second.
  const program = `cat >/dev/null; echo x >> ${runs}; [ $(wc -l < ${runs}) -gt 1 ] && echo Done || sleep 60`;
  door.say("Sent while it was off");
  const first = zack("line", "--exec", program);
  await vi.waitFor(() => readFile(runs), { timeout: 20_000 });
  first.child.kill("SIGKILL");
  await first.ended;
  expect(door.answers).toEqual([]);
  const second = zack("line", "--exec", program);
  await until(() => door.answers.length === 1);
  expect(door.answers[0].text).toBe("Done");

  const other = zack("line", "--exec", "cat");
  expect(await other.ended).toBe(5);
  expect(other.output()).toContain("already running on this computer");
  const status = zack("line", "status", "--json");
  await status.ended;
  expect(JSON.parse(status.output()).data).toMatchObject({
    running: true,
    connected: true,
    agent: "desk",
    person: "mia",
    waiting: 0,
    unsent: 0,
  });

  second.child.kill("SIGTERM");
  expect(await second.ended).toBe(0);
  const third = zack("line", "--exec", program);
  await until(() => third.output().includes("listening as @desk"));
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(door.answers).toHaveLength(1);
  expect((await readFile(runs, "utf8")).trim().split("\n")).toHaveLength(2);
}, 60_000);

it("keeps Claude's conversation across a restart", async () => {
  door.say("One");
  const first = zack("line", "--agent", "claude");
  await until(() => door.answers.length === 1);
  first.child.kill("SIGTERM");
  await first.ended;
  door.say("Two");
  zack("line", "--agent", "claude");
  await until(() => door.answers.length === 2);
  expect(door.answers.map((a) => a.text)).toEqual(["Message 1", "Message 2"]);
  const { cwd, env, args } = JSON.parse(
    await readFile(join(home, "last-run.json"), "utf8"),
  );
  expect(cwd).toBe(join(home, "zack-line", "default"));
  expect(JSON.stringify({ env, args })).not.toContain(door.token);
}, 60_000);

it("stops with a clear sentence when the sign-in is refused", async () => {
  door.refuse = { status: 401, reason: "sign_in" };
  const line = zack("line", "--exec", "cat");
  expect(await line.ended).toBe(3);
  expect(line.output()).toContain("no longer accepts this agent's sign-in");
  expect(line.output()).toContain("zack connect");
}, 60_000);

it.runIf(process.platform === "linux")(
  "installs a user service, and removes it",
  async () => {
    const calls = join(home, "systemctl-calls");
    const systemctl = join(home, "bin", "systemctl");
    await writeFile(systemctl, `#!/bin/sh\necho "$@" >> ${calls}\n`);
    await chmod(systemctl, 0o755);
    const install = zack("line", "install", "--agent", "claude");
    expect(await install.ended, install.output()).toBe(0);
    const unit = await readFile(
      join(home, ".config/systemd/user/zack-line-default.service"),
      "utf8",
    );
    expect(unit).toContain(`"--program=${join(home, "bin", "claude")}"`);
    expect(unit).toContain(`"PATH=${join(home, "bin")}:`);
    expect(unit).not.toContain(door.token);
    expect(await readFile(calls, "utf8")).toBe(
      "--user daemon-reload\n--user enable zack-line-default.service\n--user restart zack-line-default.service\n",
    );
    const remove = zack("line", "uninstall");
    expect(await remove.ended).toBe(0);
    expect(await readFile(calls, "utf8")).toContain("disable --now");
    await expect(
      readFile(join(home, ".config/systemd/user/zack-line-default.service")),
    ).rejects.toThrow("ENOENT");
  },
  60_000,
);
