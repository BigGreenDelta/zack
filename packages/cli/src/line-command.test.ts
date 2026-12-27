import { type ChildProcess, spawn } from "node:child_process";
import {
  chmod,
  mkdir,
  mkdtemp,
  readFile,
  stat,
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

  const kept = join(home, ".local/state/zack/line/default/state.json");
  // The first one is done writing.
  await vi.waitFor(
    async () =>
      expect(JSON.parse(await readFile(kept, "utf8"))).toMatchObject({
        queue: [],
        outbox: [],
      }),
    { timeout: 20_000 },
  );
  const before = await stat(kept);
  const other = zack("line", "--exec", "cat", "--folder", join(home, "new"));
  expect(await other.ended).toBe(5);
  // It wrote nothing: neither the state nor a folder.
  expect((await stat(kept)).ino).toBe(before.ino);
  await expect(stat(join(home, "new"))).rejects.toThrow("ENOENT");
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
  await until(() => third.output().includes("listening"));
  expect(door.requestedEvents).toBe(false);
  expect(door.requestedFiles).toBe(false);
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
  expect(first.output()).toContain(`the agent's folder is ${cwd}`);
  expect(JSON.stringify({ env, args })).not.toContain(door.token);
}, 60_000);

it("goes on after a program that left something running, and after /stop", async () => {
  const waits = join(home, "waits");
  const line = zack(
    "line",
    "--exec",
    `read x; case $x in *bg) setsid sleep 30 2>/dev/null & esac; [ "$x" = "stay bg" ] && touch ${waits} && sleep 30; echo "re: $x"`,
  );
  await until(() => door.connected());
  door.say("bg");
  await until(() => door.answers.length === 1);
  door.say("stay bg");
  await vi.waitFor(() => stat(waits), { timeout: 20_000 });
  door.say("/stop");
  door.say("after");
  await until(() => door.answers.length === 3);
  expect(door.answers.map((a) => a.text)).toEqual([
    "re: bg",
    "Stopped. Parts may be done already.",
    "re: after",
  ]);
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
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
    const path = join(home, ".config/systemd/user/zack-line-default.service");
    await writeFile(systemctl, "#!/bin/sh\necho No bus >&2; exit 1\n");
    const failing = zack("line", "uninstall");
    expect(await failing.ended).toBe(2);
    expect(failing.output()).toContain("did not stop the service: No bus");
    await writeFile(path, unit);
    await writeFile(systemctl, `#!/bin/sh\necho "$@" >> ${calls}\n`);
    const remove = zack("line", "uninstall");
    expect(await remove.ended).toBe(0);
    expect(await readFile(calls, "utf8")).toContain("disable --now");
    await expect(readFile(path)).rejects.toThrow("ENOENT");
  },
  60_000,
);

async function keyring(file = "config.json") {
  const config = join(home, ".config", "zack", file);
  const oauth = { clientId: "agent", store: "keychain" };
  await writeFile(config, JSON.stringify({ url: door.url, oauth }));
  const entry = JSON.stringify({
    clientId: oauth.clientId,
    accessToken: door.token,
    refreshToken: "invented-refresh",
    expiresAt: Date.now() + 600_000,
  });
  await writeFile(
    join(home, "bin", "secret-tool"),
    `#!/bin/sh
echo "$1" >> "$HOME/lookups"
[ -f "$HOME/unlocked" ] || exit 1
echo '${entry}'
`,
    { mode: 0o755 },
  );
  return () => writeFile(join(home, "unlocked"), "");
}

it.runIf(process.platform === "linux")(
  "starts listening by itself when the keyring unlocks",
  async () => {
    const unlock = await keyring();
    const line = zack("line", "--exec", "cat");
    await until(() => line.output().includes("keyring is locked"));
    expect(door.calls).toEqual([]);
    await unlock();
    await until(() => door.connected());
    line.child.kill("SIGTERM");
    expect(await line.ended).toBe(0);
    expect(line.output()).toContain("zack --profile default connect --new");
  },
  60_000,
);

it.runIf(process.platform === "linux")(
  "keeps waiting quietly for an unavailable keyring until stopped",
  async () => {
    await keyring("profile-desk.json");
    const line = zack("--profile", "desk", "line", "--exec", "cat");
    await until(() => line.output().includes("keyring is locked"));
    const lookups = () => readFile(join(home, "lookups"), "utf8");
    const first = await lookups();
    await vi.waitFor(async () => expect(await lookups()).not.toBe(first), {
      timeout: 10_000,
    });
    expect(door.calls).toEqual([]);
    expect(line.output()).toContain("zack --profile desk connect --new");
    expect(line.output().match(/keyring is locked/g)).toHaveLength(1);
    line.child.kill("SIGTERM");
    expect(await line.ended).toBe(0);
    const status = zack("--profile", "desk", "auth", "status");
    expect(await status.ended).not.toBe(0);
    expect(status.output()).toContain("keychain is locked");
    expect(status.output()).toContain("zack --profile desk connect --new");
  },
  60_000,
);

it.runIf(process.platform === "linux")(
  "stops when the server rejects the keyring sign-in and its refresh",
  async () => {
    const unlock = await keyring();
    await unlock();
    door.refuse = { status: 401, reason: "sign_in" };
    const line = zack("line", "--exec", "cat");
    expect(await line.ended).toBe(3);
    expect(line.output()).toContain("no longer accepts");
  },
  60_000,
);

it.runIf(process.platform === "linux")(
  "bounds a keyring lookup that never answers",
  async () => {
    await keyring();
    await writeFile(
      join(home, "bin", "secret-tool"),
      "#!/bin/sh\nexec sleep 60\n",
    );
    const status = zack("auth", "status");
    expect(await status.ended).not.toBe(0);
    expect(status.output()).toContain("keychain is locked");
    expect(door.calls).toEqual([]);
  },
  20_000,
);

it
  .runIf(process.platform === "linux")
  .each(["locked", "hanging lookup", "hanging deletion"])(
  "reports incomplete keyring cleanup on logout (%s)",
  async (state) => {
    await keyring();
    if (state !== "locked")
      await writeFile(
        join(home, "bin", "secret-tool"),
        `#!/bin/sh
[ "$1" = "${state === "hanging lookup" ? "lookup" : "clear"}" ] && exec sleep 60
exit 1
`,
      );
    const logout = zack("logout");
    expect(await logout.ended).toBe(0);
    expect(logout.output()).toContain(
      "Could not remove the stored sign-in from the keyring",
    );
    expect(logout.output()).not.toContain("Disconnected");
    expect(door.calls).toEqual([]);
    const config = join(home, ".config", "zack", "config.json");
    expect(JSON.parse(await readFile(config, "utf8"))).toEqual({
      url: door.url,
    });
  },
  10_000,
);

it("recovers across kills before Stop and after the server took its answer", async () => {
  door.events = true;
  door.files = "on";
  const linkId = door.linkId ?? undefined;
  const id = door.say("Attachment", {
    from: "telegram",
    linkId,
    thread: "5",
    expiresAt: new Date(Date.now() + 300_000).toISOString(),
    files: [
      {
        id: "00000000-0000-4000-8000-000000000200",
        kind: "document",
        name: "private.pdf",
        mime: "application/pdf",
        forwarded: false,
        caption: "private caption",
        part: "1",
        size: 4,
      },
    ],
  });
  const calls = (path: string) =>
    door.calls.filter((call) => call.path === path);
  const launch = () => zack("line", "--agent", "claude");
  door.broken.push(
    { path: "files/get", how: "hang" },
    { path: "files/get", how: "hang" },
    { path: "files/text", how: "holdReceipt" },
  );
  const first = launch();
  await until(() => calls("files/get").length === 1);
  first.child.kill("SIGKILL");
  await first.ended;
  expect(door.answers).toHaveLength(0);

  const second = launch();
  await until(() => calls("files/get").length === 2);
  door.event(id);
  await until(() => door.answers.length === 1);
  second.child.kill("SIGKILL");
  await second.ended;
  const kept = join(home, ".local/state/zack/line/default/state.json");
  const saved = async () => JSON.parse(await readFile(kept, "utf8"));
  expect(await saved()).toMatchObject({
    done: [id],
    queue: [],
    outbox: [{ ref: `${id}.1`, replyTo: id }],
  });
  expect(JSON.stringify(await saved())).not.toContain("private");

  const following = door.say("Next", { from: "telegram", linkId });
  launch();
  await until(() => door.answers.length >= 2);
  await vi.waitFor(async () => expect((await saved()).outbox).toEqual([]), {
    timeout: 20_000,
  });
  expect(calls("files/get")).toHaveLength(2);
  expect(calls("files/text")).toHaveLength(2);
  expect(door.answers.map(({ replyTo, text }) => [replyTo, text])).toEqual([
    [id, "Stopped. Parts may be done already."],
    [following, "Message 1"],
  ]);
}, 60_000);
