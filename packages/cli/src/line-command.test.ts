import { type ChildProcess, spawn } from "node:child_process";
import {
  chmod,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rename,
  stat,
  symlink,
  unlink,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { LineApproval } from "@zack/core/line-approval";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { type Answer, type Door, startDoor } from "../test/line-door.ts";
import { LineStore } from "./line-state.ts";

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
      SHELL: "/bin/bash",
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
  expect(door.requestedThreads).toBe(false);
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
  expect(first.output()).not.toContain(cwd);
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

it.each(["missing", "absolute", "directory", "permissions", "quotes"])(
  "rejects an unusable converter before listening: %s",
  async (how) => {
    const file = join(home, "private converter");
    if (how === "permissions")
      await writeFile(file, "example", { mode: 0o600 });
    const command =
      how === "missing"
        ? "absent-converter-example"
        : how === "quotes"
          ? "'invalid"
          : `"${how === "directory" ? home : file}"`;
    const line = zack("line", "--agent=claude", "--convert", command);
    expect(await line.ended).toBe(2);
    expect(line.output()).toContain(
      how === "quotes"
        ? "matching quotes"
        : "--convert needs an executable program",
    );
    expect(line.output()).not.toContain("private");
    expect(door.calls).toEqual([]);
  },
);

it("documents the disk requirement and the scope of own setup", async () => {
  const line = zack("line", "--help");
  expect(await line.ended).toBe(0);
  expect(line.output()).toMatch(/--no-inbox[\s\S]*disk.*hard links/);
  expect(line.output()).toContain("Codex reads global AGENTS.md");
  expect(line.output()).toContain("runs the Zack server or its bot");
  expect(line.output()).toContain(
    "your private schedules. Groups and webhooks never use it.",
  );
  expect(line.output()).toContain(
    "Turn off group answers, schedules and webhooks.",
  );
});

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
    const converter = join(home, "bin", "convert-example");
    await symlink(process.execPath, converter);
    const install = zack(
      "line",
      "install",
      "--agent",
      "claude",
      "--parallel=8",
      "--own-setup",
      "--permission-mode",
      "plan",
      "--projects",
      home,
      "--no-own-sessions",
      "--no-groups",
      "--no-follow-ups",
      "--no-inbox",
      "--convert",
      "convert-example --markdown",
      "--no-chores",
    );
    expect(await install.ended, install.output()).toBe(0);
    const unit = await readFile(
      join(home, ".config/systemd/user/zack-line-default.service"),
      "utf8",
    );
    expect(unit).toContain(`"--program=${join(home, "bin", "claude")}"`);
    expect(unit).toContain(`"--projects=${home}"`);
    expect(unit).toContain('"--no-own-sessions"');
    expect(unit).toContain('"--no-groups"');
    expect(unit).toContain('"--no-chores"');
    expect(unit).toContain('"--no-follow-ups"');
    expect(unit).toContain('"--no-inbox"');
    expect(unit).toContain(`"--convert=${converter} --markdown"`);
    expect(unit).toContain('"--parallel=8"');
    expect(unit).toContain('"--own-setup"');
    expect(unit).toContain('"SHELL=/bin/bash"');
    expect(unit).toContain('"--permission-mode=plan"');
    expect(unit).toContain("KillMode=control-group");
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
    threadOutbox: [{ ref: `${id}.1`, replyTo: id }],
  });
  expect(JSON.stringify(await saved())).not.toContain("private");

  const following = door.say("Next", { from: "telegram", linkId });
  launch();
  await until(() => door.answers.length >= 2);
  await vi.waitFor(
    async () => expect((await saved()).threadOutbox).toEqual([]),
    {
      timeout: 20_000,
    },
  );
  expect(calls("files/get")).toHaveLength(2);
  expect(calls("files/text")).toHaveLength(2);
  expect(door.answers.map(({ replyTo, text }) => [replyTo, text])).toEqual([
    [id, "Stopped. Parts may be done already."],
    [following, "Message 1"],
  ]);
}, 60_000);

const chore = (tier: string, action = "", leaseSeconds = 30) => ({
  status: 200,
  body: {
    id: "job",
    tier,
    leaseSeconds,
    system: "private instructions",
    prompt: `private data ${action}`,
    schema: { type: "object" },
  },
});
const choreCalls = () =>
  door.calls.filter((call) => call.path.startsWith("/api/v1/chores/"));
const again = { status: 200, body: { state: "again", note: "private note" } };
const done = { status: 200, body: { state: "done" } };

it("does one chore at a time without Telegram and corrects an answer once", async () => {
  door.linkId = null;
  door.chores.push(
    { status: 204 },
    chore("fast"),
    again,
    done,
    chore("balanced", "empty"),
    { status: 409 },
    chore("deep", "string"),
    done,
    { status: 200, body: { idle: true, again: 600 } },
  );
  const line = zack("line", "--agent", "claude", "--model", "chat-model");
  await until(() => choreCalls().length >= 9);
  expect(line.output()).toContain("No Telegram");
  expect(line.output()).not.toContain("private");
  const next = {
    path: "/api/v1/chores/next",
    body: { programs: ["claude"], wait: 25 },
  };
  const answer = (model: string, corrected = false) => ({
    path: "/api/v1/chores/job/answer",
    body: { text: JSON.stringify({ model, corrected }) },
  });
  expect(choreCalls()).toEqual([
    next,
    next,
    answer("haiku"),
    answer("haiku", true),
    next,
    answer("sonnet"),
    next,
    answer("opus"),
    next,
  ]);
  await expect(stat(join(home, "conversations.json"))).rejects.toMatchObject({
    code: "ENOENT",
  });
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
});

it("reports failures without logging the input or accepting unsafe startup events", async () => {
  door.chores.push(
    chore("fast", "extra"),
    done,
    chore("fast", "external"),
    done,
    chore("fast", "server"),
    done,
    chore("fast", "skill"),
    done,
    chore("fast", "out"),
    done,
    chore("fast", "limit"),
    done,
    chore("fast"),
    again,
    again,
    done,
  );
  const line = zack("line", "--agent", "claude");
  await until(() => door.chores.length === 0);
  expect(
    choreCalls()
      .filter((call) => call.path.endsWith("/failed"))
      .map((call) => call.body),
  ).toEqual([
    { reason: "program" },
    { reason: "program" },
    { reason: "program" },
    { reason: "program" },
    { reason: "signed_out" },
    { reason: "limit", until: "2030-01-01T00:00:00.000Z" },
    { reason: "program" },
  ]);
  expect(line.output()).not.toContain("private");
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
});

it("answers chat during a hanging chore and removes its folder on timeout", async () => {
  door.chores.push(chore("fast", "hang", 6), done);
  const line = zack("line", "--agent", "claude");
  const cwd = await vi.waitFor(() => readFile(join(home, "running"), "utf8"), {
    timeout: 15000,
  });
  door.say("Hello");
  await until(() => door.answers.length);
  expect(choreCalls()).toHaveLength(1);
  await until(() => choreCalls().length >= 3);
  expect(choreCalls()[1]).toEqual({
    path: "/api/v1/chores/job/failed",
    body: { reason: "timeout" },
  });
  await expect(stat(cwd)).rejects.toMatchObject({ code: "ENOENT" });
  expect(line.output()).not.toContain("404");
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
});

it("skips chore polling with --no-chores", async () => {
  door.say("Hello");
  const line = zack("line", "--agent", "claude", "--no-chores");
  await until(() => door.answers.length);
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
  expect(choreCalls()).toEqual([]);
});

it("starts a queued chat before asking for chores on restart", async () => {
  const store = await LineStore.open(
    join(home, ".local/state/zack/line/default"),
  );
  await store.change(({ queue }) => {
    queue.push({
      id: "waiting",
      text: "hang",
      at: new Date().toISOString(),
      replyTo: null,
      confirmed: true,
      runs: 0,
    });
  });
  const line = zack("line", "--agent", "claude");
  await vi.waitFor(() => stat(join(home, "last-run.json")), { timeout: 15000 });
  expect(choreCalls()).toEqual([]);
  door.say("/stop");
  await until(() => choreCalls().length);
  expect(choreCalls()).toHaveLength(1);
  expect(line.output()).not.toContain("404");
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
});

it.each<NodeJS.Signals>(
  process.platform === "win32" ? ["SIGTERM"] : ["SIGTERM", "SIGHUP"],
)(
  "returns a hanging chore on %s before exiting, even to an older server",
  async (signal) => {
    door.chores.push(chore("fast", "hang"), { status: 422 });
    const line = zack("line", "--agent", "claude");
    await vi.waitFor(() => readFile(join(home, "running"), "utf8"), {
      timeout: 15000,
    });
    line.child.kill(signal);
    expect(await line.ended).toBe(0);
    expect(choreCalls()[1]).toEqual({
      path: "/api/v1/chores/job/failed",
      body: { reason: "stopped" },
    });
  },
);

const launchThreads = (...extra: string[]) => {
  door.events = true;
  door.files = "on";
  const program = fileURLToPath(
    new URL("../test/thread-standin.mjs", import.meta.url),
  );
  return zack(
    "line",
    "--agent=claude",
    "--parallel=2",
    "--no-chores",
    "--program",
    program,
    ...extra,
  );
};
const topic = (thread: string, text = "Hold here") =>
  door.say(text, {
    thread,
    from: "telegram",
    linkId: door.linkId ?? undefined,
  });
const release = (id: string) => writeFile(join(home, `${id}.go`), "");
const attempt = async (id: string, index = 0) =>
  vi.waitFor(
    async () => {
      const rows = (await readFile(join(home, id), "utf8")).trim().split("\n");
      return JSON.parse(rows[index]);
    },
    { timeout: 20000 },
  );
const answered = (id: string) => door.answers.find((a) => a.ref === `${id}.1`);

it("recovers two running children, starts waiting topics in order and resets just one session", async () => {
  const first = topic("1");
  const second = topic("2");
  const third = topic("3");
  const fourth = topic("4");
  const line = launchThreads();
  const [a, b] = await Promise.all([attempt(first), attempt(second)]);
  expect(door.requestedThreads).toBe(true);
  expect(a.session).not.toBe(b.session);
  expect(a.cwd).toBe(b.cwd);
  expect(a.turn).not.toBe(b.turn);
  const statePath = join(home, ".local/state/zack/line/default/state.json");
  await vi.waitFor(
    async () => {
      const state = JSON.parse(await readFile(statePath, "utf8"));
      expect(state.sessions[`Claude Code:1`]).toEqual({
        id: a.session,
        started: true,
      });
      expect(state.sessions[`Claude Code:2`]).toEqual({
        id: b.session,
        started: true,
      });
      expect(state.queue).toEqual([]);
      expect(state.threadQueue).toHaveLength(4);
    },
    { timeout: 20000 },
  );
  const running = () =>
    door.calls
      .filter((c) => c.path === "event")
      .map(
        (c) =>
          c.body as { kind: string; caps: string[]; runs: { id: string }[] },
      )
      .filter((event) => event.kind === "state")
      .at(-1);
  await until(() => running()?.runs.length === 2 && door.answers.length === 2);
  expect(running()?.caps).toEqual(["threads", "follow_ups"]);
  expect(
    running()
      ?.runs.map((r) => r.id)
      .sort(),
  ).toEqual([first, second]);
  const notices = () =>
    door.answers
      .filter((a) => a.ref.endsWith(".waiting"))
      .map((a) => a.replyTo)
      .sort();
  expect(notices()).toEqual([third, fourth]);
  line.child.kill("SIGKILL");
  await line.ended;

  const again = launchThreads();
  const [a2, b2] = await Promise.all([attempt(first, 1), attempt(second, 1)]);
  expect(a2).toMatchObject({
    session: a.session,
    resumed: true,
    interrupted: true,
  });
  expect(b2).toMatchObject({
    session: b.session,
    resumed: true,
    interrupted: true,
  });
  expect(a2.turn).not.toBe(a.turn);
  expect(b2.turn).not.toBe(b.turn);
  door.event(second);
  await until(() => answered(second));
  expect(answered(second)?.text).toContain("Stopped");
  await attempt(third);
  await expect(stat(join(home, fourth))).rejects.toMatchObject({
    code: "ENOENT",
  });
  await release(first);
  await attempt(fourth);
  const stopped = topic("3", "/stop");
  await until(() => answered(stopped));
  expect(answered(stopped)?.text).toContain("Stopped");
  expect(answered(fourth)).toBeUndefined();
  await release(fourth);
  await until(() => answered(first) && answered(fourth));
  const reset = topic("1", "/new");
  const fresh = topic("1", "Next");
  const same = topic("2", "Next");
  await until(() => answered(reset) && answered(fresh) && answered(same));
  expect((await attempt(fresh)).session).not.toBe(a.session);
  expect(await attempt(same)).toMatchObject({
    session: b.session,
    resumed: true,
  });
  expect(notices()).toEqual([third, fourth]);
  again.child.kill("SIGTERM");
  expect(await again.ended).toBe(0);
  expect(
    (await readdir(a.cwd)).filter((name) => name.startsWith("turn-")),
  ).toEqual([]);
}, 90_000);

it("sends text from another child during a held file receipt", async () => {
  door.used = true;
  const id = "00000000-0000-4000-8000-000000000200";
  const bytes = Buffer.from("private bytes");
  door.inputs.set(id, bytes);
  door.broken.push({ path: "files/answer", how: "holdReceipt" });
  const file = door.say("File attachment.", {
    model: "sonnet",
    effort: "max",
    from: "telegram",
    linkId: door.linkId ?? undefined,
    thread: "1",
    expiresAt: new Date(Date.now() + 300_000).toISOString(),
    files: [
      {
        id,
        kind: "document",
        name: "private.pdf",
        mime: "application/pdf",
        forwarded: false,
        caption: "Return private file",
        part: "1",
        size: bytes.length,
      },
    ],
  });
  const other = topic("2");
  const line = launchThreads();
  await until(() => door.uploads.length === 1);
  const after = topic("1", "Next");
  await attempt(after);
  await release(other);
  await until(() => answered(other));
  expect(door.uploads).toEqual([bytes]);
  expect(answered(after)).toBeUndefined();
  expect(
    JSON.stringify(door.calls.filter((c) => c.path === "event")) +
      line.output(),
  ).not.toContain("private");
  line.child.kill("SIGTERM");
  await line.ended;
  const again = launchThreads();
  await until(() => answered(after));
  expect(door.uploads).toEqual([bytes, bytes]);
  expect(await attempt(file)).toMatchObject({ model: "sonnet", effort: "max" });
  expect(answered(file)).not.toHaveProperty("used");
  expect(door.answers.find((a) => a.ref === `${file}.file`)).toMatchObject({
    used: measured,
  });
  expect(door.answers.filter((a) => a.ref === `${file}.file`)).toHaveLength(1);
  expect((await attempt(after)).session).toBe((await attempt(file)).session);
  again.child.kill("SIGTERM");
  expect(await again.ended).toBe(0);
}, 60_000);

const additions = async (id: string, count: number) =>
  vi.waitFor(
    async () => {
      const rows = (await readFile(join(home, `${id}.added`), "utf8"))
        .trim()
        .split("\n");
      expect(rows).toHaveLength(count);
      return rows.map((row) => JSON.parse(row) as string);
    },
    { timeout: 20_000 },
  );

const snapshots = () =>
  door.calls
    .filter((call) => call.path === "event")
    .map(
      (call) =>
        call.body as {
          kind: string;
          runs: { id: string; taken?: string[] }[];
          caps: string[];
          approvals?: LineApproval[];
        },
    )
    .filter((event) => event.kind === "state");
const taken = (id: string) =>
  snapshots()
    .at(-1)
    ?.runs.find((run) => run.id === id)?.taken;
const localState = async () =>
  JSON.parse(
    await readFile(
      join(home, ".local/state/zack/line/default/state.json"),
      "utf8",
    ),
  );

it("feeds two threads independently and stops at a queued reset", async () => {
  const a = topic("1");
  const b = topic("11");
  const line = launchThreads();
  const [first] = await Promise.all([attempt(a), attempt(b)]);
  const one = topic("1", "More");
  const two = topic("1", "Repeat replay");
  const reset = topic("1", "/new");
  const after = topic("1", "After");
  const long = "part ".repeat(500);
  const three = topic("11", long);
  const four = topic("11", "End");
  const cmd = topic("11", "/other option");
  const behind = topic("11", "Later");
  expect(await additions(a, 2)).toEqual(["More", "Repeat replay"]);
  expect(await additions(b, 1)).toEqual([`${long}\nEnd`]);
  await until(() => taken(a)?.length === 2 && taken(b)?.length === 2);
  expect(taken(a)).toEqual([one, two]);
  expect(taken(b)).toEqual([three, four]);
  expect(door.answers).toEqual([]);
  await release(a);
  await until(() => answered(after));
  expect(door.answers.map((x) => x.replyTo)).toEqual([a, reset, after]);
  expect((await attempt(after)).session).not.toBe(first.session);
  await release(b);
  await until(() => answered(behind));
  expect(door.answers.map((x) => x.replyTo)).toEqual([
    a,
    reset,
    after,
    b,
    cmd,
    behind,
  ]);
  expect((await localState()).done.sort()).toEqual(
    [a, b, one, two, reset, after, three, four, cmd, behind].sort(),
  );
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 60_000);

it("drains a replay after the result and leaves an unacknowledged write for its own turn", async () => {
  door.used = true;
  const a = topic("1", "Hold here. Drain after result");
  const b = topic("2");
  launchThreads();
  await Promise.all([attempt(a), attempt(b)]);
  const late = topic("1", "Late");
  const next = topic("2", "No replay");
  await Promise.all([additions(a, 1), additions(b, 1)]);
  await until(() => snapshots().at(-1)?.runs.length === 2);
  expect(taken(a)).toBeUndefined();
  expect(taken(b)).toBeUndefined();
  await Promise.all([release(a), release(b)]);
  await until(() => answered(a) && answered(next));
  expect(answered(a)?.text).toBe("Done\n\nAlso done");
  expect(answered(a)).toMatchObject({ used: twice });
  expect(answered(late)).toBeUndefined();
  expect(answered(b)?.text).toBe("Done");
  expect(door.answers).toHaveLength(3);
  expect((await localState()).done.sort()).toEqual([a, b, late, next].sort());
}, 60_000);

it("keeps the finished answer when a late replay fails or has no result", async () => {
  door.used = true;
  const failed = topic("1", "Hold here. Drain after result. Fail late");
  const quiet = topic("2", "Hold here. Drain after result. Exit late");
  const line = launchThreads();
  await Promise.all([attempt(failed), attempt(quiet)]);
  const a = topic("1", "Late");
  const b = topic("2", "Late");
  await Promise.all([additions(failed, 1), additions(quiet, 1)]);
  await Promise.all([release(failed), release(quiet)]);
  // The two threads can send their first parts before the failure arrives.
  await until(() => door.answers.length === 3);
  expect(answered(failed)?.text).toBe("Done");
  expect(answered(failed)).not.toHaveProperty("used");
  expect(door.answers.find((x) => x.ref === `${failed}.2`)).toMatchObject({
    used: twice,
  });
  expect(answered(quiet)?.text).toBe("Done");
  expect(door.answers.find((x) => x.ref === `${failed}.2`)?.text).toContain(
    "ended with an error",
  );
  expect((await localState()).done.sort()).toEqual(
    [failed, quiet, a, b].sort(),
  );
  expect(line.output() + JSON.stringify(door.answers)).not.toContain("private");
}, 60_000);

it.each(["before", "holdReceipt"] as const)(
  "sends the final taken list when a state request is interrupted (%s)",
  async (how) => {
    const first = topic("1");
    launchThreads();
    await attempt(first);
    await until(() => snapshots().at(-1)?.runs[0]?.id === first);
    door.broken.push({ path: "event", how });
    const a = topic("1", "More");
    await until(() => taken(first)?.includes(a));
    const expected = [a];
    const before = snapshots().length;
    if (how === "holdReceipt") {
      expected.push(topic("1", "Last"));
      await additions(first, 2);
    }
    await release(first);
    await until(() => answered(first));
    if (how === "holdReceipt") door.receipts[0]();
    await until(() => snapshots().at(-1)?.runs.length === 0);
    expect(
      snapshots()
        .slice(before)
        .map((s) => s.runs[0]?.taken),
    ).toEqual([expected, undefined]);
    expect(door.answers.map((x) => x.text)).toEqual(["Done"]);
  },
  60_000,
);

it("Stop and child failure finish just the replayed additions", async () => {
  const a = topic("1");
  const b = topic("2", "Hold here. Crash on release");
  launchThreads();
  await Promise.all([attempt(a), attempt(b)]);
  const first = topic("1", "More");
  const second = topic("2", "More");
  await until(() => taken(a)?.includes(first) && taken(b)?.includes(second));
  const next = topic("1", "No replay");
  const other = topic("2", "No replay");
  await Promise.all([additions(a, 2), additions(b, 2)]);
  door.event(a);
  await release(b);
  await until(() => answered(next) && answered(other));
  expect(answered(a)?.text).toContain("Stopped");
  expect(answered(b)?.text).not.toBe("Done");
  expect(door.answers.map((x) => x.replyTo).sort()).toEqual(
    [a, b, next, other].sort(),
  );
  expect((await localState()).done.sort()).toEqual(
    [a, b, first, second, next, other].sort(),
  );
}, 60_000);

it("keeps standard input and separate answers with --no-follow-ups", async () => {
  const first = topic("1");
  launchThreads("--no-follow-ups");
  expect((await attempt(first)).streaming).toBe(false);
  const second = topic("1", "Later");
  await until(() => door.taken().includes(second));
  expect(snapshots()[0].caps).toEqual(["threads"]);
  await release(first);
  await until(() => answered(second));
  expect(door.answers.map((x) => x.replyTo)).toEqual([first, second]);
  expect((await attempt(second)).resumed).toBe(true);
}, 60_000);

it("joins a slash word in a long question even with --no-follow-ups", async () => {
  const long = "part ".repeat(500);
  topic("1", long);
  const last = topic("1", "/etc is a folder");
  launchThreads("--no-follow-ups");
  await until(() => answered(last));
  expect(door.answers.map((x) => x.replyTo)).toEqual([last]);
  expect((await attempt(last)).prompt).toContain(`${long}\n/etc is a folder`);
}, 60_000);

function sendFile(
  thread: string,
  photo: boolean,
  hold: boolean | string = false,
) {
  const id = crypto.randomUUID();
  const data = photo
    ? Buffer.from(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
        "base64",
      )
    : Buffer.from("private bytes");
  door.inputs.set(id, data);
  return door.say("Attachment", {
    thread,
    from: "telegram",
    linkId: door.linkId ?? undefined,
    expiresAt: new Date(Date.now() + 300_000).toISOString(),
    files: [
      {
        id,
        part: "1",
        kind: photo ? "photo" : "document",
        name: photo ? "private.png" : "private.pdf",
        mime: photo ? "image/png" : "application/pdf",
        size: data.length,
        caption:
          typeof hold === "string"
            ? hold
            : hold
              ? "Hold here"
              : "private caption",
        forwarded: false,
      },
    ],
  });
}

it("queues additions during a photo download and keeps a file addition private on Stop", async () => {
  door.broken.push({ path: "files/get", how: "holdReceipt" });
  const photo = sendFile("1", true, true);
  const other = topic("2");
  const line = launchThreads();
  await until(() => door.receipts.length);
  const text = topic("1", "Also this");
  await attempt(other);
  const file = sendFile("2", false);
  const next = sendFile("2", true);
  await until(() => taken(other)?.includes(next));
  expect(taken(other)).toEqual([file, next]);
  const { turn, cwd } = await attempt(other);
  const [pdf, image] = await additions(other, 2);
  expect(pdf).toContain(`${turn}/in/01.pdf`);
  expect(image).toContain(`${turn}/in/02.png`);
  expect(image).not.toContain("private.pdf");
  expect(await readFile(join(cwd, turn, "in", "01.pdf"), "utf8")).toBe(
    "private bytes",
  );
  door.receipts[0]();
  await until(() => taken(photo)?.includes(text));
  expect(await additions(photo, 1)).toEqual(["Also this"]);
  await release(photo);
  await until(() => answered(photo));
  door.event(other);
  await until(() => door.answers.some((x) => x.ref === `${other}.2`));
  expect(answered(other)?.text).toContain("private bytes");
  expect(door.calls.filter((c) => c.path === "answer")).toEqual([]);
  const events = door.calls.filter((c) => c.path === "event");
  expect(JSON.stringify(events) + line.output()).not.toContain("private");
  expect((await localState()).done.sort()).toEqual(
    [photo, other, text, file, next].sort(),
  );
}, 60_000);

it("cancels a late download at EOF and retries the file as its own turn", async () => {
  door.broken.push({ path: "files/get", how: "hang" });
  const first = topic("1");
  launchThreads();
  await attempt(first);
  const next = sendFile("1", true);
  await until(() => door.calls.some((c) => c.path === "files/get"));
  await release(first);
  await until(() => door.aborted && answered(next));
  expect(door.answers.map((a) => a.replyTo)).toEqual([first, next]);
  expect(door.calls.filter((c) => c.path === "files/get")).toHaveLength(2);
}, 60_000);

it("gives additions their own turns after the third interruption", async () => {
  const first = topic("1");
  const added = [];
  for (let i = 0; i < 3; i++) {
    const line = launchThreads();
    await attempt(first, i);
    added.push(topic("1", "No replay"));
    await additions(first, i + 1);
    line.child.kill("SIGKILL");
    await line.ended;
  }
  const last = topic("1", "Later");
  launchThreads();
  await until(() => answered(last));
  expect(answered(first)?.text).toContain("cut off three times");
  expect(door.answers.slice(1).map((x) => [x.replyTo, x.text])).toEqual(
    [...added, last].map((id) => [id, "Done"]),
  );
}, 60_000);

it.each(["unknown", "files_unavailable", "off"] as const)(
  "answers the interrupted question even if its added file is gone (%s)",
  async (how) => {
    const first = topic("1");
    const line = launchThreads();
    await attempt(first);
    const photo = sendFile("1", true);
    await until(() => taken(first)?.includes(photo));
    line.child.kill("SIGKILL");
    await line.ended;
    if (how !== "off") door.broken.push({ path: "files/get", how });
    await release(first);
    const last = topic("1", "Later");
    launchThreads();
    if (how === "off") door.files = "off";
    await until(() => answered(last));
    expect(answered(first)?.text).toBe("Done");
    expect((await attempt(first, 1)).interrupted).toBe(true);
    if (how === "unknown") expect(answered(photo)).toBeUndefined();
    else if (how === "off")
      expect(answered(photo)?.text).toContain("Files are off");
    else
      expect(answered(photo)?.text).toContain("File transfer is unavailable");
    expect((await localState()).done.sort()).toEqual(
      [first, photo, last].sort(),
    );
  },
  60_000,
);

it("sends the file of a finished answer even if a late round fails", async () => {
  launchThreads();
  await until(() => door.connected());
  const first = sendFile(
    "1",
    false,
    "Hold here. Return private file. Drain after result. Fail late",
  );
  await attempt(first);
  topic("1", "Late");
  await additions(first, 1);
  await release(first);
  await until(() => door.uploads.length === 1);
  expect(answered(first)?.text).toBe("Done");
  expect(door.answers[1].text).toContain("ended with an error");
}, 60_000);

it.each(["unknown", "files_unavailable", "off"] as const)(
  "answers a text addition even if the file of the question is gone (%s)",
  async (how) => {
    const line = launchThreads();
    await until(() => door.connected());
    const photo = sendFile("1", true, true);
    await attempt(photo);
    const added = topic("1", "More");
    await until(() => taken(photo)?.includes(added));
    line.child.kill("SIGKILL");
    await line.ended;
    if (how !== "off") door.broken.push({ path: "files/get", how });
    launchThreads();
    if (how === "off") door.files = "off";
    await until(() => answered(added));
    expect(answered(added)?.text).toBe("Done");
    expect((await localState()).done.sort()).toEqual([photo, added].sort());
  },
  60_000,
);

it("recovers offered groups across kills before replay, after replay and during answer saves", async () => {
  const expected: string[] = [];
  const answeredIds: string[] = [];
  let line = launchThreads();
  for (const phase of ["offered", "echoed", "saving", "saving"]) {
    if (phase === "echoed") expected.push(topic("1", "part ".repeat(500)));
    const first = topic(
      "1",
      phase === "echoed" ? "/etc Hold here" : "Hold here",
    );
    const original = await attempt(first);
    const text = phase === "offered" ? "No replay" : "More";
    const next = topic("1", text);
    expected.push(first, next);
    answeredIds.push(first);
    await additions(first, 1);
    if (phase !== "offered") await until(() => taken(first)?.includes(next));
    if (phase === "saving") await release(first);
    await new Promise((resolve) => setTimeout(resolve, Math.random() * 45));
    line.child.kill("SIGKILL");
    await line.ended;
    line = launchThreads();
    await until(() => line.output().includes("listening"));
    if (phase !== "saving") {
      const retried = await attempt(first, 1);
      expect(retried).toMatchObject({
        session: original.session,
        interrupted: true,
      });
      expect(retried.prompt).toContain(text);
      if (phase === "echoed")
        expect(retried.prompt).toContain("part \n/etc Hold here");
      await until(() => taken(first)?.includes(next));
      await release(first);
    }
    await until(() => answered(first));
    await vi.waitFor(
      async () => {
        const state = await localState();
        expect(state.done.sort()).toEqual([...expected].sort());
        expect(state.threadQueue).toEqual([]);
        expect(state.threadOutbox).toEqual([]);
      },
      { timeout: 20_000 },
    );
    expect(door.answers.map((x) => [x.replyTo, x.text])).toEqual(
      answeredIds.map((id) => [id, "Done"]),
    );
  }
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 90_000);

it("starts the next Codex turn with the same session while a receipt waits", async () => {
  door.events = true;
  door.files = "on";
  door.broken.push({ path: "answer", how: "holdReceipt" });
  const first = topic("1");
  zack(
    "line",
    "--agent=codex",
    "--allow-broader-permissions",
    "--program",
    fileURLToPath(new URL("../test/thread-standin.mjs", import.meta.url)),
  );
  const { session } = await attempt(first);
  const second = topic("1", "Next");
  await until(() => door.taken().includes(second));
  await release(first);
  expect(await attempt(second)).toMatchObject({
    session,
    resumed: true,
    streaming: false,
  });
  expect(snapshots()[0].caps).toEqual(["threads"]);
  await until(() => door.receipts.length);
  door.receipts[0]();
  await until(() => answered(second));
  expect(door.answers.map((x) => x.replyTo)).toEqual([first, second]);
}, 60_000);

it("keeps unacknowledged messages queued at the time limit", async () => {
  const { runLine } = await import("./line-listener.ts");
  const { claudeAgent } = await import("./line-agents.ts");
  const folder = join(home, "folder");
  await mkdir(folder);
  door.events = true;
  door.files = "on";
  door.used = true;
  const first = topic("1", "Measure. Hold here");
  const stop = new AbortController();
  const store = await LineStore.open(join(home, "state"));
  vi.stubEnv("HOME", home);
  const agent = await claudeAgent({
    folder,
    program: fileURLToPath(
      new URL("../test/thread-standin.mjs", import.meta.url),
    ),
  });
  const running = runLine({
    home: join(home, "state"),
    folder,
    store,
    agent,
    minutes: 0.05,
    signal: stop.signal,
    credentials: async () => ({ url: door.url, token: door.token }),
    recheck: async () => false,
    log: () => {},
  });
  try {
    await attempt(first);
    const accepted = topic("1", "More");
    const waiting = topic("1", "No replay");
    await additions(first, 2);
    await until(() => answered(waiting));
    expect(answered(first)).toMatchObject({ resume: true, used: partial });
    expect(door.answers.map((x) => x.replyTo)).toEqual([first, waiting]);
    expect(store.data.done).toEqual([first, accepted, waiting]);
  } finally {
    stop.abort();
    await running;
    vi.unstubAllEnvs();
  }
}, 60_000);

it("keeps messages already waiting for a slot in their original turns", async () => {
  const first = topic("1");
  const second = topic("2");
  launchThreads();
  await Promise.all([attempt(first), attempt(second)]);
  const waiting = topic("3");
  const another = topic("3", "Waiting too");
  await until(() => door.taken().includes(another));
  await release(first);
  await attempt(waiting);
  await release(waiting);
  await until(() => answered(another) || answered(waiting));
  expect((await attempt(another)).resumed).toBe(true);
  await until(() => answered(another));
  expect(
    door.answers.filter((x) => x.ref.endsWith(".1")).map((x) => x.replyTo),
  ).toEqual([first, waiting, another]);
  await release(second);
  await until(() => answered(second));
}, 60_000);

it("recovers questions across kills after the manifest, during delivery and inside the last turn", async () => {
  door.question = true;
  door.used = true;
  const first = topic("4", "Ask twice. Hold here");
  let line = launchThreads();
  const original = await attempt(first);
  await vi.waitFor(() => stat(join(home, `${first}.asked`)), {
    timeout: 20000,
  });
  const addition = topic("4", "Remember the date");
  await until(() => taken(first)?.includes(addition));
  const restart = async () => {
    line.child.kill("SIGKILL");
    await line.ended;
    line = launchThreads();
  };
  await restart();
  const retry = await attempt(first, 1);
  expect(retry.session).toBe(original.session);
  expect(retry.prompt).toContain("Remember the date");
  expect(retry.prompt).not.toContain("questions.json");
  // The first answer blocks its already committed question.
  door.broken.push({ path: "answer", how: "holdReceipt" });
  await release(first);
  await until(() => door.receipts.length === 1);
  expect((await localState()).threadOutbox).toHaveLength(2);
  await restart();
  await until(() => door.answers.length === 2);
  expect(door.answers[1]).toMatchObject({
    question: { prompt: "When?" },
    used: measured,
    replyTo: first,
  });
  // Lose the next question's receipt. The reply reaches the queue first.
  door.broken.push({ path: "files/text", how: "holdReceipt" });
  const typed = topic("4", "Friday");
  await until(() => door.receipts.length === 2);
  expect(door.answers[2]).toMatchObject({
    question: { prompt: "Backup day?" },
    replyTo: typed,
  });
  const last = door.say("Tomorrow. Hold here", {
    thread: "4",
    from: "telegram",
    linkId: door.linkId ?? undefined,
    pick: true,
    replyTo: { id: door.answers[2].id, text: door.answers[2].text },
  });
  await until(() => door.taken().includes(last));
  await restart();
  const final = await attempt(last);
  expect(final.prompt).toMatch(
    /When\?[\s\S]*Friday[\s\S]*Backup day\?[\s\S]*Tomorrow\. Hold here/,
  );
  expect(final.session).toBe(original.session);
  await restart();
  const again = await attempt(last, 1);
  expect(again.interrupted).toBe(true);
  expect(again.prompt).toContain("Friday");
  expect(again.prompt).toContain("Tomorrow. Hold here");
  await release(last);
  await until(() => answered(last));
  expect(door.answers.map((a) => a.replyTo)).toEqual([
    first,
    first,
    typed,
    last,
  ]);
  await vi.waitFor(
    async () => expect((await localState()).threadOutbox).toEqual([]),
    { timeout: 20000 },
  );
  expect((await localState()).done.sort()).toEqual(
    [first, addition, typed, last].sort(),
  );
  expect(JSON.stringify(await localState())).not.toContain("Backup day?");
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 90000);

it("lets Codex ask, stops an unfinished list and continues only after the final choice", async () => {
  door.files = "on";
  door.events = door.question = true;
  const line = zack(
    "line",
    "--agent=codex",
    "--allow-broader-permissions",
    "--program",
    fileURLToPath(new URL("../test/thread-standin.mjs", import.meta.url)),
  );
  const stopped = topic("1", "Ask twice. Hold here");
  await vi.waitFor(() => stat(join(home, `${stopped}.asked`)), {
    timeout: 20000,
  });
  door.event(stopped);
  await until(() => answered(stopped));
  expect(answered(stopped)?.text).toContain("Stopped");
  const first = topic("1", "Ask twice");
  const start = await attempt(first);
  await until(() => door.answers.length === 3);
  expect(door.answers[2]).toMatchObject({
    replyTo: first,
    question: { prompt: "When?" },
  });
  const typed = topic("1", "Friday");
  await until(() => door.answers.length === 4);
  expect(door.answers[3]).toMatchObject({
    replyTo: typed,
    question: { prompt: "Backup day?" },
  });
  const last = topic("1", "Monday");
  const end = await attempt(last);
  expect(end).toMatchObject({ session: start.session, resumed: true });
  expect(end.prompt).toMatch(
    /When\?[\s\S]*Friday[\s\S]*Backup day\?[\s\S]*Monday/,
  );
  await until(() => answered(last));
  expect(door.answers).toHaveLength(5);
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 60000);

const measured = {
  in: 5,
  cached: 3,
  out: 2,
  usd: 0.125,
  ms: 73,
  model: "claude-sample",
};
const twice = { in: 10, cached: 6, out: 4, usd: 0.25, ms: expect.any(Number) };
const partial = { in: 5, cached: 2, ms: expect.any(Number) };

it("keeps a picked model on retry, ignores additions and isolates session commands", async () => {
  door.used = door.question = true;
  const send = (text: string, model?: string, effort?: string, pick?: true) =>
    door.say(text, {
      thread: "5",
      from: "telegram",
      linkId: door.linkId ?? undefined,
      model,
      effort,
      pick,
    });
  const first = send("Hold here", "sonnet", "high");
  const line = launchThreads("--model=opus");
  const initial = await attempt(first);
  expect(initial).toMatchObject({
    model: "sonnet",
    effort: "high",
    disabled: true,
    resumed: false,
  });
  expect(snapshots()[0]).toMatchObject({
    caps: ["threads", "follow_ups", "compact", "context", "usage"],
    choices: {
      model: "opus",
      models: ["fable", "opus", "sonnet", "haiku"].map((value) => ({ value })),
      efforts: ["low", "medium", "high", "xhigh", "max"],
    },
  });
  const added = send("Include this", "haiku", "low");
  await until(() => taken(first)?.includes(added));
  const compact = send("/compact keep notes", "claude-sample[1m]", "xhigh");
  const context = send("/context");
  const usage = send("/usage");
  await until(() => door.taken().includes(usage));
  line.child.kill("SIGKILL");
  await line.ended;
  const next = launchThreads("--model=opus");
  const retry = await attempt(first, 1);
  expect(retry).toMatchObject({
    model: "sonnet",
    effort: "high",
    session: initial.session,
    resumed: true,
  });
  expect(retry.prompt).toContain("Include this");
  expect(retry.prompt).not.toContain("/compact");
  await release(first);
  await until(() => answered(usage));
  expect(door.answers.map((a) => a.replyTo)).toEqual([
    first,
    compact,
    context,
    usage,
  ]);
  expect(answered(first)).toMatchObject({ used: measured });
  expect(answered(compact)).toMatchObject({
    text: "Compacted",
    used: measured,
  });
  expect(answered(context)).toMatchObject({ format: "md" });
  expect(answered(compact)).not.toHaveProperty("format");
  expect(answered(usage)).not.toHaveProperty("format");
  expect(await attempt(compact)).toMatchObject({
    model: "claude-sample[1m]",
    effort: "xhigh",
  });
  for (const [id, prompt] of [
    [compact, "/compact keep notes"],
    [context, "/context"],
    [usage, "/usage"],
  ]) {
    expect(await attempt(id)).toMatchObject({
      prompt,
      safe: true,
      disabled: false,
      streaming: false,
      resumed: true,
      session: initial.session,
    });
  }
  for (const text of [
    "/usage extra",
    "/other",
    "/compact word\n/custom",
    `/compact ${"a".repeat(513)}`,
    "/context",
  ]) {
    const id = send(
      text,
      "--flag",
      "--flag",
      text === "/context" ? true : undefined,
    );
    await until(() => answered(id));
    const run = await attempt(id);
    expect(run).toMatchObject({ disabled: true, safe: false, model: "opus" });
    expect(run).not.toHaveProperty("effort");
  }
  expect(next.output() + JSON.stringify(door.answers)).not.toContain(
    "private summary",
  );
}, 60_000);

it("uses only the bundled Codex models and shared efforts, including on resume", async () => {
  door.used = door.events = true;
  door.files = "on";
  const send = (model: string, effort: string) =>
    door.say("Next", {
      from: "telegram",
      linkId: door.linkId ?? undefined,
      model,
      effort,
    });
  const first = send("large", "high");
  const start = () =>
    zack(
      "line",
      "--agent=codex",
      "--allow-broader-permissions",
      "--model=large",
      "--program",
      fileURLToPath(new URL("../test/thread-standin.mjs", import.meta.url)),
    );
  const listener = start();
  await until(() => answered(first));
  expect(snapshots()[0]).toMatchObject({
    caps: ["threads"],
    choices: {
      model: "large",
      models: [
        { value: "tiny", label: "TINY" },
        { value: "large", label: "LARGE" },
      ],
      efforts: ["high"],
    },
  });
  expect(await attempt(first)).toMatchObject({
    resumed: false,
    model: "large",
    effort: "high",
  });
  expect(answered(first)).toMatchObject({
    used: { in: 3, cached: 50, out: 7 },
  });
  // A turn from the app also advances this session's totals.
  const app = door.say("From the app", { from: "zack" });
  await until(() => answered(app));
  expect(answered(app)).not.toHaveProperty("used");
  listener.child.kill("SIGTERM");
  await listener.ended;
  const next = send("tiny", "high");
  start();
  await until(() => answered(next));
  expect(await attempt(next)).toMatchObject({
    resumed: true,
    model: "tiny",
    effort: "high",
  });
  expect(answered(next)).toMatchObject({
    used: { in: 3, cached: 50, out: 7, model: "tiny", ms: expect.any(Number) },
  });
  expect(answered(next)).not.toHaveProperty("used.usd");
  const bad = send("secret", "low");
  await until(() => answered(bad));
  const attempt3 = await attempt(bad);
  expect(attempt3.model).toBe("large");
  expect(attempt3).not.toHaveProperty("effort");
}, 60_000);

it("uses the last reported assistant counts once on Stop and omits usage on an old server", async () => {
  door.used = true;
  const first = topic("1", "Measure. Hold here");
  const listener = launchThreads();
  await vi.waitFor(() => stat(join(home, `${first}.measured`)), {
    timeout: 20000,
  });
  await until(() =>
    snapshots()
      .at(-1)
      ?.runs.some((r) => r.id === first),
  );
  door.event(first);
  await until(() => answered(first));
  expect(answered(first)).toMatchObject({ used: partial });
  expect(answered(first)).not.toHaveProperty("used.usd");
  // Only a start value is known, never the real count.
  expect(answered(first)).not.toHaveProperty("used.out");
  listener.child.kill("SIGTERM");
  await listener.ended;
  door.used = false;
  const second = topic("1", "/usage");
  launchThreads();
  await until(() => answered(second));
  expect(await attempt(second)).toMatchObject({
    resumed: true,
    disabled: true,
    safe: false,
  });
  expect(answered(second)).not.toHaveProperty("used");
  expect(snapshots().at(-1)?.caps).not.toContain("usage");
}, 60_000);

const liveAsk = async (what: string, fields: object = {}) => {
  const ask = crypto.randomUUID();
  door.ask({ ask, what, ...fields });
  return vi.waitFor(
    () => {
      const call = door.calls.find(
        ({ path, body }) =>
          path === "event" && (body as { ask?: string }).ask === ask,
      );
      expect(call).toBeDefined();
      return call?.body as {
        ok: boolean;
        reason?: string;
        data?: Record<string, unknown>;
      };
    },
    { timeout: 10000, interval: 10 },
  );
};

it("answers once when the program reports a missing conversation on resume", async () => {
  const first = door.say("First");
  zack("line", "--agent=claude", "--no-chores");
  await until(() => answered(first));
  await unlink(join(home, "conversations.json"));
  const next = door.say("Continue");
  await until(() => answered(next));
  expect(answered(next)?.text).toBe(
    "The previous conversation is gone. I started a new one.\nMessage 1",
  );
  const last = door.say("Again");
  await until(() => answered(last));
  expect(answered(last)?.text).toBe("Message 2");
  expect(door.answers).toHaveLength(3);
}, 60_000);

it("keeps the folder and the notice across a kill after a transcript disappears", async () => {
  door.sessions = door.used = true;
  door.language = "de";
  const root = join(home, "work");
  const cwd = join(root, "Sample");
  await mkdir(cwd, { recursive: true });
  await writeFile(join(home, "record"), "");
  const launch = () => launchThreads("--projects", root);
  const line = launch();
  await until(() => snapshots().length);
  const thread = "5";
  expect(await liveAsk("folder", { thread, name: "Sample" })).toMatchObject({
    ok: true,
  });
  const first = topic(thread, "First");
  await until(() => answered(first));
  const { session } = await attempt(first);
  await unlink(
    join(
      home,
      ".claude",
      "projects",
      cwd.replace(/[^a-z0-9]/gi, "-"),
      `${session}.jsonl`,
    ),
  );
  expect(await liveAsk("open", { thread, session })).toMatchObject({
    ok: false,
    reason: "gone",
  });
  expect((await localState()).projectSessions["Claude Code:5"].id).toBe(
    session,
  );
  const next = topic(thread, "Hold here");
  const fresh = await attempt(next);
  expect(fresh).toMatchObject({ cwd, resumed: false });
  expect(fresh.session).not.toBe(session);
  await vi.waitFor(
    async () => {
      expect(
        (await localState()).projectSessions["Claude Code:5"].started,
      ).toBe(true);
    },
    { timeout: 10000 },
  );
  line.child.kill("SIGKILL");
  await line.ended;
  launch();
  expect(await attempt(next, 1)).toMatchObject({
    cwd,
    session: fresh.session,
    resumed: true,
  });
  await release(next);
  await until(() => answered(next));
  expect(answered(next)).toMatchObject({
    text: "Das vorige Gespräch ist nicht mehr da. Ich habe ein neues angefangen.\nDone",
    format: "md",
    used: measured,
  });
  const last = topic(thread, "Continue");
  await until(() => answered(last));
  expect(answered(last)?.text).toBe("Done");
  expect((await attempt(last)).session).toBe(fresh.session);
  expect(door.calls.filter((c) => c.path === "answer")).toEqual([]);
}, 60_000);

it("keeps Codex totals with the conversation across moves, reset and restart", async () => {
  door.sessions = door.used = door.events = true;
  door.files = "on";
  const start = () =>
    zack(
      "line",
      "--agent=codex",
      "--allow-broader-permissions",
      "--program",
      fileURLToPath(new URL("../test/thread-standin.mjs", import.meta.url)),
    );
  const listener = start();
  const turn = async (thread: string) => {
    const id = topic(thread, "Next");
    await until(() => answered(id));
    expect(answered(id)).toMatchObject({ used: { in: 3, cached: 50, out: 7 } });
    return (await attempt(id)).session;
  };
  const session = await turn("1");
  await turn("2");
  expect(await liveAsk("open", { thread: "2", session })).toMatchObject({
    ok: true,
  });
  expect(await turn("2")).toBe(session);
  const reset = topic("2", "/new");
  await until(() => answered(reset));
  listener.child.kill("SIGTERM");
  await listener.ended;
  const before = snapshots().length;
  start();
  await until(() => snapshots().length > before);
  expect(await liveAsk("open", { thread: "1", session })).toMatchObject({
    ok: true,
  });
  expect(await turn("1")).toBe(session);
  const root = join(home, ".codex", "sessions");
  const files = await readdir(root, { recursive: true });
  const rollout = files.find((name) => name.endsWith(`-${session}.jsonl`));
  if (!rollout) throw new Error("Missing test rollout");
  await unlink(join(root, rollout));
  expect(await turn("1")).not.toBe(session);
  expect(door.answers.at(-1)?.text).toBe(
    "The previous conversation is gone. I started a new one.\nDone",
  );
}, 60_000);

it.each([false, true])(
  "runs commands and collects file answers in the chosen folder with own setup %s",
  async (own) => {
    door.chat = "private";
    door.sets = true;
    door.telegram = "1234";
    door.sessions = door.used = door.question = true;
    const root = join(home, "work");
    const cwd = join(root, "Sample");
    await mkdir(cwd, { recursive: true });
    await writeFile(join(home, "record"), "");
    const line = launchThreads(
      "--projects",
      root,
      ...(own ? ["--own-setup"] : []),
    );
    await until(() => snapshots().length);
    const thread = "4";
    expect(await liveAsk("folder", { name: "Sample", thread })).toMatchObject({
      ok: true,
    });
    const first = topic(thread, "Ask twice");
    await until(() => door.answers.length === 2);
    const { session } = await attempt(first);
    expect(door.answers[1]).toMatchObject({
      question: { prompt: "When?" },
      used: measured,
    });
    sendFile(thread, false);
    await until(() => door.answers.length === 3);
    for (const question of door.answers.slice(1)) {
      expect(question).toHaveProperty("question");
      if (own) expect(question).toHaveProperty("private", true);
      else expect(question).not.toHaveProperty("private");
    }
    const last = topic(thread, "Tomorrow");
    await until(() => answered(last));
    expect(await attempt(last)).toMatchObject({
      session,
      own,
      cwd,
      prompt: expect.stringMatching(
        /When\?[\s\S]*private caption[\s\S]*Tomorrow/,
      ),
    });
    for (const prompt of ["/usage", "/context", "/compact"]) {
      const id = topic(thread, prompt);
      await until(() => answered(id));
      expect(await attempt(id)).toMatchObject({
        session,
        cwd,
        prompt,
        own,
        safe: !own,
        restricted: !own,
        streaming: false,
      });
      expect(answered(id)).toMatchObject({ used: measured });
      if (prompt === "/context")
        expect(answered(id)).toHaveProperty("format", "md");
      else expect(answered(id)).not.toHaveProperty("format");
    }
    expect(door.calls.filter((c) => c.path === "answer")).toEqual([]);
    expect(line.output() + JSON.stringify(door.calls)).not.toMatch(
      /private caption|private bytes|private\.pdf/,
    );
  },
  60_000,
);

it("selects an existing folder, moves a conversation and keeps it private across CLI restarts", async () => {
  door.sessions = true;
  door.question = true;
  const root = join(home, "work");
  const folder = join(root, "Private folder");
  await mkdir(join(folder, ".claude"), { recursive: true });
  await writeFile(
    join(folder, ".claude", "settings.json"),
    '{"permissions":{"allow":["Bash"]}}',
  );
  await writeFile(join(folder, "CLAUDE.md"), "Unused instructions");
  await writeFile(join(home, "record"), "");
  const launch = (...extra: string[]) =>
    launchThreads("--projects", root, "--no-own-sessions", ...extra);
  const line = launch();
  await until(() => snapshots().length);
  expect(snapshots()[0].caps).toContain("sessions");
  expect(snapshots()[0].caps).toContain("folders");
  door.broken.push({ path: "event", how: "slow_down" });
  const ask = crypto.randomUUID();
  door.ask({ ask, what: "status" });
  door.ask({ ask, what: "status" });
  await until(
    () =>
      door.calls.filter((call) => (call.body as { ask?: string })?.ask === ask)
        .length === 2,
  );
  expect(await liveAsk("folders", { page: 0 })).toMatchObject({
    data: { items: [{ name: "Private folder" }] },
  });
  const thread = "20";
  expect(
    await liveAsk("folder", { name: "Private folder", thread }),
  ).toMatchObject({ ok: true });
  expect(
    await liveAsk("rename", { title: "Private name", thread }),
  ).toMatchObject({ ok: true });
  const first = topic(thread, "Hold here");
  const row = await attempt(first);
  expect(row).toMatchObject({ cwd: folder, restricted: true });
  const session = row.session;
  expect(await liveAsk("open", { session, thread: "40" })).toMatchObject({
    reason: "busy",
  });
  expect(await liveAsk("rename", { session, title: "No" })).toMatchObject({
    reason: "busy",
  });
  await release(first);
  await until(() => answered(first));
  expect(await liveAsk("sessions", { page: 0, thread })).toMatchObject({
    data: {
      items: [{ id: session, title: "Private name", current: true, thread }],
    },
  });
  expect(
    await liveAsk("history", { session, count: 30, thread }),
  ).toMatchObject({
    data: { messages: [{ from: "person", text: "Saved words" }] },
  });
  expect(await liveAsk("open", { session, thread: "40" })).toMatchObject({
    ok: true,
    data: { folder: "Private folder" },
  });
  expect(await liveAsk("status", { thread })).toMatchObject({
    data: { folder: "Private folder", running: false, waiting: 0 },
  });
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
  const previous = snapshots().length;
  door.chat = "private";
  door.sets = true;
  const next = launch("--own-setup");
  await until(() => snapshots().length > previous);
  expect(await liveAsk("status", { thread: "40" })).toMatchObject({
    data: { session, title: "Private name" },
  });
  const resumed = topic("40", "Continue");
  const other = topic(thread, "Start fresh");
  await until(() => answered(resumed) && answered(other));
  expect(await attempt(resumed)).toMatchObject({
    cwd: folder,
    own: true,
    resumed: true,
    session,
  });
  expect(answered(resumed)).toMatchObject({ private: true });
  expect((await attempt(other)).session).not.toBe(session);
  expect(door.calls.filter((c) => c.path === "answer")).toEqual([]);
  for (const output of [
    line.output(),
    next.output(),
    JSON.stringify(
      door.calls.filter(
        (c) =>
          c.path === "event" && (c.body as { kind: string }).kind !== "reply",
      ),
    ),
  ])
    expect(output).not.toMatch(/Private folder|Private name|Saved words/);
}, 60000);

it("waits for the old child to exit before retrying a killed listener's turn", async () => {
  const id = topic("9", "Hold here. Stay alive");
  const first = launchThreads();
  const initial = await attempt(id);
  const statePath = join(home, ".local/state/zack/line/default/state.json");
  await vi.waitFor(
    async () => {
      const saved = JSON.parse(await readFile(statePath, "utf8"));
      expect(saved.sessions["Claude Code:9"].started).toBe(true);
      expect(saved.children[initial.session].pid).toBeGreaterThan(0);
    },
    { timeout: 10000 },
  );
  first.child.kill("SIGKILL");
  await first.ended;
  await vi.waitFor(() => stat(join(home, `${id}.orphan`)));
  launchThreads();
  await until(() => door.streams >= 2);
  const retry = await attempt(id, 1);
  expect(await stat(join(home, `${id}.finished`))).toBeDefined();
  expect(retry).toMatchObject({
    session: initial.session,
    resumed: true,
    interrupted: true,
  });
  await release(id);
  await until(() => answered(id));
}, 60000);

it("ignores session asks from a server without support", async () => {
  launchThreads();
  await until(() => snapshots().length);
  expect(snapshots()[0].caps).not.toContain("sessions");
  door.ask({ ask: crypto.randomUUID(), what: "rename", title: "Ignored" });
  const message = topic("1", "Hello");
  await until(() => answered(message));
  expect(
    door.calls.some(
      (c) =>
        c.path === "event" && (c.body as { kind: string }).kind === "reply",
    ),
  ).toBe(false);
});

it("keeps every answer and addition after a kill if the file of an earlier answer is gone", async () => {
  door.question = true;
  topic("4", "Ask twice");
  const line = launchThreads();
  await until(() => door.answers.length === 2);
  sendFile("4", false);
  await until(() => door.answers.length === 3);
  const last = topic("4", "Tomorrow. Hold here");
  await attempt(last);
  const added = topic("4", "More");
  await until(() => taken(last)?.includes(added));
  line.child.kill("SIGKILL");
  await line.ended;
  door.broken.push({ path: "files/get", how: "unknown" });
  launchThreads();
  const again = await attempt(last, 1);
  expect(again.prompt).toMatch(/Tomorrow\. Hold here[\s\S]*More/);
  await release(last);
  await until(() => answered(last));
  expect(answered(last)?.text).toBe("Done");
}, 60_000);

it("keeps the questions of a finished answer even if a late round fails", async () => {
  door.question = true;
  launchThreads();
  await until(() => door.connected());
  const first = topic(
    "1",
    "Ask twice. Hold here. Drain after result. Fail late",
  );
  await attempt(first);
  topic("1", "Late");
  await additions(first, 1);
  await release(first);
  await until(() => door.answers.length === 3);
  expect(answered(first)?.text).toBe("Done");
  expect(door.answers[2]).toMatchObject({
    replyTo: first,
    question: { prompt: "When?" },
  });
}, 60_000);

it("confirms compaction in the language of the person", async () => {
  door.used = true;
  door.language = "de";
  const id = topic("1", "/compact");
  launchThreads();
  await until(() => answered(id));
  expect(answered(id)?.text).toBe("Kontext gekürzt.");
}, 60_000);

it("delivers queued command text after a restart on a server without usage", async () => {
  door.used = true;
  door.broken.push({ path: "files/text", how: "hang" });
  const id = topic("1", "/usage");
  const listener = launchThreads();
  await until(() => door.calls.some((call) => call.path === "files/text"));
  listener.child.kill("SIGKILL");
  await listener.ended;
  door.used = false;
  launchThreads();
  await until(() => answered(id));
  expect(answered(id)?.text).toBe("Done");
  expect(answered(id)).not.toHaveProperty("used");
  expect(door.answers).toHaveLength(1);
}, 60_000);

it("keeps files in each folder and hides inbox paths in session titles after a restart", async () => {
  door.chat = "private";
  door.sets = true;
  door.sessions = true;
  door.telegram = "12345";
  const thread = "3";
  const root = join(home, "work");
  const project = join(root, "Sample");
  const base = join(home, "zack-line", "default");
  await mkdir(project, { recursive: true });
  await writeFile(join(home, "record"), "");
  const launch = () => launchThreads("--projects", root, "--own-setup");
  const choose = async (name: string) => {
    expect(await liveAsk("folder", { thread, name })).toMatchObject({
      ok: true,
    });
  };
  const send = async (folder: string) => {
    const id = sendFile(thread, false);
    await until(() => answered(id));
    const run = await attempt(id);
    expect(run).toMatchObject({ cwd: folder, own: true });
    const path = JSON.parse(
      run.prompt
        .split("\n")
        .find((line: string) => line.startsWith('{"path":')),
    ).path;
    expect(path).toMatch(/^\.telegram-inbox\/12345\//);
    expect(await readFile(join(folder, path), "utf8")).toBe("private bytes");
    return { path, session: run.session };
  };
  const first = launch();
  const own = await send(base);
  await choose("Sample");
  const away = await send(project);
  expect(away.session).not.toBe(own.session);
  first.child.kill("SIGTERM");
  await first.ended;
  const file = join(
    home,
    ".claude",
    "projects",
    project.replace(/[^a-z0-9]/gi, "-"),
    `${away.session}.jsonl`,
  );
  await writeFile(
    file,
    (await readFile(file, "utf8")).replace("Saved words", away.path),
  );
  const before = snapshots().length;
  const second = launch();
  await until(() => snapshots().length > before);
  expect(await liveAsk("sessions", { thread, page: 0 })).toMatchObject({
    data: { items: [{ id: away.session, title: away.session, current: true }] },
  });
  expect(await liveAsk("status", { thread })).toMatchObject({
    data: { title: away.session },
  });
  await choose("Agent's own folder");
  const back = await send(base);
  expect(back.session).toBe(own.session);
  expect(await readdir(join(base, ".telegram-inbox", "12345"))).toHaveLength(2);
  expect(await readdir(join(project, ".telegram-inbox", "12345"))).toHaveLength(
    1,
  );
  expect(first.output() + second.output()).not.toMatch(
    /12345|private\.pdf|private bytes|private caption/,
  );
}, 60_000);

it("reuses an inbox file after a kill before the program starts in its chosen folder", async () => {
  await writeFile(join(home, "record"), "");
  door.sessions = true;
  door.telegram = "12345";
  const root = join(home, "projects");
  const cwd = join(root, "Example");
  await mkdir(cwd, { recursive: true });
  const script = join(home, "converter.mjs");
  await writeFile(
    script,
    `
    import {writeFileSync} from "node:fs";
    const parent = process.ppid;
    writeFileSync(process.argv[2],process.argv[3]);
    setInterval(() => {
      if (process.ppid !== parent) process.exit(0);
    }, 25);
  `,
  );
  const start = () =>
    launchThreads(
      "--projects",
      root,
      "--convert",
      `node "${script}" "${home}/started"`,
    );
  const first = start();
  await until(() => snapshots().length);
  expect(
    await liveAsk("folder", { thread: "3", name: "Example" }),
  ).toMatchObject({ ok: true });
  const id = sendFile("3", false, "Hold here");
  const path = await vi.waitFor(() => readFile(join(home, "started"), "utf8"), {
    timeout: 20000,
  });
  expect(path.startsWith(`${join(cwd, ".telegram-inbox", "12345")}/`)).toBe(
    true,
  );
  expect(await readFile(path, "utf8")).toBe("private bytes");
  await expect(stat(join(home, id))).rejects.toMatchObject({ code: "ENOENT" });
  first.child.kill("SIGKILL");
  await first.ended;
  await writeFile(script, "console.log('# Converted')");
  door.inputs.clear();
  const second = start();
  const run = await attempt(id);
  expect(run.cwd).toBe(cwd);
  expect(run.prompt).toContain(`${path.slice(cwd.length + 1)}.md`);
  expect(await readFile(`${path}.md`, "utf8")).toBe("# Converted\n");
  second.child.kill("SIGKILL");
  await second.ended;
  const third = start();
  await release(id);
  await until(() => answered(id));
  expect((await attempt(id, 1)).prompt).toContain(
    `${path.slice(cwd.length + 1)}.md`,
  );
  expect(door.calls.filter((c) => c.path === "files/get")).toHaveLength(1);
  expect(await readdir(join(cwd, ".telegram-inbox", "12345"))).toHaveLength(2);
  expect(first.output() + second.output() + third.output()).not.toMatch(
    /12345|private|convert a document/,
  );
}, 60000);

it("replays the pending part of a file set after a kill and ignores Stop after the run", async () => {
  door.chat = "private";
  door.sets = door.used = true;
  const id = topic("1", "Return a set");
  door.broken.push({ path: "files/answer", how: "holdReceipt" });
  const first = launchThreads("--own-setup");
  await until(() => door.receipts.length);
  expect(answered(id)).toMatchObject({ private: true });
  expect(door.answers[1]).toMatchObject({
    ref: `${id}.file`,
    set: { n: 1, of: 3 },
  });
  door.event(id);
  await until(() => snapshots().at(-1)?.runs.length === 0);
  first.child.kill("SIGKILL");
  await first.ended;
  launchThreads();
  await until(() => door.answers.length === 4);
  expect(door.answers.map((part) => part.ref)).toEqual(
    ["1", "file", "file.2", "file.3"].map((n) => `${id}.${n}`),
  );
  expect(door.answers[3]).toMatchObject({ used: measured });
  expect(door.uploads.map(String)).toEqual(["a", "a", "b", "c"]);
  expect(
    door.calls
      .filter((call) => call.path === "files/answer")
      .map((call) => call.body),
  ).toMatchObject([1, 1, 2, 3].map((n) => ({ set: { n, of: 3 } })));
}, 60000);

it.each(["claude", "codex"])(
  "uses the same %s session across setup changes only for the linked private chat",
  async (agent) => {
    door.events = door.sets = door.used = true;
    door.files = "on";
    door.chat = "private";
    const start = (own: boolean) =>
      zack(
        "line",
        "--agent",
        agent,
        "--no-chores",
        "--program",
        fileURLToPath(new URL("../test/thread-standin.mjs", import.meta.url)),
        ...(agent === "codex" ? ["--allow-broader-permissions"] : []),
        ...(own ? ["--own-setup"] : []),
      );
    let session: string | undefined;
    for (const own of [false, true, false]) {
      const line = start(own);
      const id = topic("7", "Continue here");
      await until(() => answered(id));
      const run = await attempt(id);
      expect(run).toMatchObject({
        own,
        resumed: !!session,
        session: session ?? expect.any(String),
      });
      session = run.session;
      if (own) {
        expect(line.output()).toContain("can run commands on this computer");
        expect(answered(id)).toMatchObject({ private: true, format: "md" });
        const failed = topic("7", "Error after answer");
        await until(() => door.answers.some((a) => a.ref === `${failed}.2`));
        expect(door.answers.filter((a) => a.replyTo === failed)).toMatchObject([
          { private: true, format: "md", text: "Done" },
          {
            private: true,
            text: expect.stringContaining("ended with an error"),
          },
        ]);
        door.chat = undefined;
        const older = topic("8", "Older server");
        const app = door.say("From the app", { from: "zack", chat: "private" });
        const group = door.say("Group", {
          from: "telegram",
          thread: "9",
          linkId: door.linkId ?? undefined,
          chat: "group",
        });
        for (const next of [older, app, group]) {
          await until(() => answered(next));
          expect((await attempt(next)).own).toBe(false);
        }
        door.chat = "private";
      }
      line.child.kill("SIGTERM");
      expect(await line.ended).toBe(0);
    }
  },
  90000,
);

it("takes only marked messages of the current link for private and loses no answer to an older server", async () => {
  door.chat = "private";
  door.sets = door.question = true;
  const line = launchThreads("--own-setup");
  const linkId = door.linkId ?? undefined;
  const others = [
    { from: undefined, chat: "private" },
    { from: "zack", chat: "private" },
    { from: "telegram", chat: "private" },
    { from: "telegram", linkId, chat: "group" },
  ].map((row, i) =>
    door.say("Hello", { thread: `${20 + i}`, ...row } as Parameters<
      typeof door.say
    >[1]),
  );
  for (const id of others) {
    await until(() => answered(id));
    expect((await attempt(id)).own).toBe(false);
  }
  // One earlier answer from elsewhere keeps the whole question closed.
  topic("2", "Ask twice");
  const asked = (prompt: string) =>
    door.answers.some((a) =>
      JSON.stringify(a).includes(`"prompt":"${prompt}"`),
    );
  await until(() => asked("When?"));
  door.chat = undefined;
  topic("2", "Today");
  await until(() => asked("Backup day?"));
  expect(door.answers.at(-1)).toHaveProperty("private", true);
  door.chat = "private";
  const last = topic("2", "Tomorrow");
  await until(() => answered(last));
  expect((await attempt(last)).own).toBe(false);
  // The server goes back to an older version while the program works.
  const held = topic("3");
  expect((await attempt(held)).own).toBe(true);
  const waiting = topic("4", "Hold here");
  expect((await attempt(waiting)).own).toBe(true);
  const { streams } = door;
  door.sets = false;
  door.drop();
  await until(() => door.streams > streams);
  // Same link and chat, but this connection no longer confirms private delivery.
  const addition = topic("3", "Keep separate");
  await until(() => door.taken().includes(addition));
  await release(held);
  const later = topic("5", "Later");
  await release(waiting);
  await until(() => answered(later));
  expect((await attempt(later)).own).toBe(false);
  expect(await attempt(addition)).toMatchObject({ own: false });
  // The later answer in the same thread does not wait for the held one.
  await until(() => answered(addition));
  expect(answered(held)).toBeUndefined();
  expect(answered(waiting)).toBeUndefined();
  expect(line.output()).toContain("private answers wait");
  door.sets = true;
  door.drop();
  await until(() => answered(held) && answered(waiting) && answered(addition));
  for (const id of [held, waiting])
    expect(answered(id)).toMatchObject({ text: "Done", private: true });
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 60000);

it("checks the sender of every saved answer before resuming a private question", async () => {
  door.chat = "private";
  door.sets = door.question = true;
  const first = launchThreads("--own-setup");
  topic("2", "Ask twice");
  await until(() => door.answers.length === 2);
  topic("2", "Today");
  await until(() => door.answers.length === 3);
  first.child.kill("SIGTERM");
  await first.ended;
  const store = await LineStore.open(
    join(home, ".local/state/zack/line/default"),
  );
  await store.change(({ scope }) => {
    const replies = scope?.questions?.["2"].replies[0] ?? expect.fail();
    replies.push({ ...replies[0], id: crypto.randomUUID(), from: "zack" });
  });
  launchThreads("--own-setup");
  const last = topic("2", "Tomorrow");
  await until(() => answered(last));
  expect((await attempt(last)).own).toBe(false);
}, 60000);

it("keeps private steps generic, takes private additions and refuses an unconfirmed permission", async () => {
  door.chat = "private";
  door.sets = door.used = true;
  const line = launchThreads("--own-setup", "--permission-mode", "acceptEdits");
  const first = door.say("Show steps. Hold here. Denied", {
    from: "telegram",
    thread: "3",
    linkId: door.linkId ?? undefined,
    model: "sonnet",
    effort: "high",
  });
  expect(await attempt(first)).toMatchObject({
    own: true,
    model: "sonnet",
    effort: "high",
    permissionMode: "acceptEdits",
    streaming: true,
  });
  const added = topic("3", "One more");
  await until(() => taken(first)?.includes(added));
  const steps = () =>
    door.calls.filter((c) => c.path === "event").map((c) => c.body);
  await until(() =>
    steps().some((body) => (body as { kind: string }).kind === "steps"),
  );
  expect(steps()).toContainEqual(
    expect.objectContaining({
      steps: [
        { name: "Bash", text: "" },
        { name: "Tool", text: "" },
      ],
    }),
  );
  door.chat = undefined;
  const unknown = topic("3", "Another chat");
  await until(() => door.taken().includes(unknown));
  await release(first);
  await until(() => answered(unknown));
  expect((await attempt(unknown)).own).toBe(false);
  expect(door.answers.filter((a) => a.replyTo === first)).toMatchObject([
    { private: true, text: "Done", format: "md" },
    {
      private: true,
      text: expect.stringContaining("refused permission"),
      used: measured,
    },
  ]);
  door.chat = "private";
  const refused = topic("3", "Denied with answer");
  await until(() => door.answers.some((a) => a.ref === `${refused}.2`));
  expect(door.answers.filter((a) => a.replyTo === refused)).toMatchObject([
    { private: true, format: "md", text: "I could still answer" },
    { private: true, text: expect.stringContaining("refused permission") },
  ]);
  for (const [prompt, answer] of [
    ["Denied without answer", "refused permission"],
    ["Noisy hook", "Done"],
    ["Broken hook", "Claude Code"],
    ["Wrong mode", "permission mode"],
    ["/other", "Done"],
  ]) {
    const next = topic("3", prompt);
    await until(() => answered(next));
    expect(answered(next)?.text).toContain(answer);
    if (prompt === "/other")
      expect((await attempt(next)).prompt).not.toMatch(/^\//);
  }
  expect(
    line.output() + JSON.stringify(steps()) + JSON.stringify(door.answers),
  ).not.toContain("hidden");
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 60000);
it("answers in the app and leaves a project folder that can no longer be used", async () => {
  door.sessions = true;
  const root = join(home, "work");
  const cwd = join(root, "Sample");
  await mkdir(cwd, { recursive: true });
  await writeFile(join(home, "record"), "");
  const line = launchThreads("--projects", root);
  await until(() => snapshots().length);
  const main = async (text: string, from: "telegram" | "zack" = "telegram") => {
    const id = door.say(text, {
      from,
      ...(from === "telegram" && { linkId: door.linkId ?? undefined }),
    });
    await until(() => answered(id));
    const { text: said, scopedText } = answered(id) as Answer & {
      scopedText?: string;
    };
    return { id, said: scopedText ?? said };
  };
  const base = join(home, "zack-line", "default");
  const dir = join(
    home,
    ".claude",
    "projects",
    base.replace(/[^a-z0-9]/gi, "-"),
  );
  const session = crypto.randomUUID();
  await mkdir(dir, { recursive: true });
  await writeFile(
    join(dir, `${session}.jsonl`),
    JSON.stringify({
      type: "user",
      sessionId: session,
      cwd: base,
      message: { content: "Private" },
    }),
  );
  expect(await liveAsk("open", { session })).toMatchObject({ ok: true });
  expect((await main("From the app", "zack")).said).toContain(
    "cannot use this terminal conversation",
  );
  await main("/new", "zack");
  const refused = expect.stringContaining("cannot use the chosen project");
  const choose = () => liveAsk("folder", { name: "Sample" });
  expect(await choose()).toMatchObject({ ok: true });
  expect((await main("From the app", "zack")).said).toEqual(refused);
  const kept = await main("/new");
  expect(kept.said).toContain("New conversation");
  expect((await attempt((await main("Still there")).id)).cwd).toBe(cwd);
  await main("/new", "zack");
  expect((await main("From the app", "zack")).said).toBe("Done");
  expect(await choose()).toMatchObject({ ok: true });
  line.child.kill("SIGTERM");
  await line.ended;
  const other = join(home, "other");
  await mkdir(join(other, "Sample"), { recursive: true });
  let before = snapshots().length;
  const moved = launchThreads("--projects", other);
  await until(() => snapshots().length > before);
  expect((await main("Continue")).said).toEqual(refused);
  await main("/new");
  const reset = await main("Back home");
  expect((await attempt(reset.id)).cwd).toBe(
    join(home, "zack-line", "default"),
  );
  expect(await choose()).toMatchObject({ ok: true });
  moved.child.kill("SIGTERM");
  await moved.ended;
  before = snapshots().length;
  launchThreads();
  await until(() => snapshots().length > before);
  expect((await main("Continue")).said).toEqual(refused);
  await main("/new");
  const next = await main("Continue");
  expect(next.said).toBe("Done");
  expect((await attempt(next.id)).cwd).not.toBe(cwd);
}, 60_000);

it("retries an occupied first id once without announcing a lost conversation", async () => {
  const store = await LineStore.open(
    join(home, ".local/state/zack/line/default"),
  );
  const { id } = store.session();
  await writeFile(
    join(home, "conversations.json"),
    JSON.stringify({ [id]: [] }),
  );
  const first = door.say("First");
  zack("line", "--agent=claude", "--no-chores");
  await until(() => answered(first));
  expect(answered(first)?.text).toBe("Message 1");
  expect((await localState()).session.id).not.toBe(id);
  expect(door.answers).toHaveLength(1);
}, 60_000);

it("returns to the main conversation even if the project disappeared and retries a read failure", async () => {
  door.sessions = true;
  const root = join(home, "work");
  const cwd = join(root, "Sample");
  await mkdir(cwd, { recursive: true });
  await writeFile(join(home, "record"), "");
  launchThreads("--projects", root);
  await until(() => snapshots().length);
  const send = async () => {
    const id = door.say("Continue", {
      from: "telegram",
      linkId: door.linkId ?? undefined,
    });
    await until(() => answered(id));
    return id;
  };
  const first = await attempt(await send());
  expect(await liveAsk("folder", { name: "Sample" })).toMatchObject({
    ok: true,
  });
  expect((await attempt(await send())).cwd).toBe(cwd);
  await rename(root, join(home, "moved"));
  const name = "Agent's own folder";
  expect(await liveAsk("folders", { page: 0 })).toMatchObject({
    data: { items: [{ name }] },
  });
  expect(await liveAsk("folder", { name })).toMatchObject({
    ok: true,
    data: { name },
  });
  const file = join(
    home,
    ".claude",
    "projects",
    first.cwd.replace(/[^a-z0-9]/gi, "-"),
    `${first.session}.jsonl`,
  );
  await chmod(file, 0);
  try {
    expect(answered(await send())?.text).toBe(
      "I could not read the conversation. Please try again.",
    );
  } finally {
    await chmod(file, 0o600);
  }
  await writeFile(file, '{"type":"future","data":"other format"}\n');
  expect(await attempt(await send())).toMatchObject({
    session: first.session,
    cwd: first.cwd,
    resumed: true,
  });
}, 60_000);

it("gives drafts to a Claude listener only, whatever its own setup", async () => {
  Object.assign(door, {
    files: "on",
    events: true,
    work: true,
    workDrafts: true,
  });
  const root = join(home, "work");
  await mkdir(root);
  const own = ["--own-setup", "--projects", root];
  const codex = zack(
    "line",
    "--agent=codex",
    "--allow-broader-permissions",
    "--program",
    fileURLToPath(new URL("../test/thread-standin.mjs", import.meta.url)),
  );
  await until(() => door.streams === 1);
  expect(door.requestedWorkDrafts).toBe(false);
  codex.child.kill("SIGTERM");
  expect(await codex.ended).toBe(0);

  await mkdir(join(home, ".claude"), { recursive: true });
  await writeFile(
    join(home, ".claude", ".credentials.json"),
    JSON.stringify({ claudeAiOauth: { accessToken: "invented" } }),
  );
  zack("line", "--agent", "claude", "--no-chores", ...own);
  await until(() => door.streams === 2);
  expect(door.requestedWorkDrafts).toBe(true);
  const order = {
    kind: "draft",
    run: crypto.randomUUID(),
    key: crypto.randomUUID(),
  };
  const texts = { link: door.linkId, prompt: "fixed", text: "chat marker" };
  door.offer({ ...order, ...texts });
  await until(() => door.replies.has(order.run));
  // The stand-in does not start as closed as a draft wants it.
  expect(door.replies.get(order.run)).toEqual({ ...order, reason: "unsafe" });
}, 60_000);

it("accepts group work only with a willing Claude listener and server", async () => {
  door.files = "on";
  door.events = true;
  door.work = true;
  const row = {
    run: crypto.randomUUID(),
    link: crypto.randomUUID(),
    from: "Member",
    thread: "5",
    text: "group marker",
    at: new Date().toISOString(),
  };
  door.jobs.set(row.run, row);
  const start = (...args: string[]) =>
    zack("line", "--agent", "claude", "--no-chores", ...args);
  const disabled = start("--no-groups");
  await until(() => door.streams === 1);
  expect(door.requestedWork).toBe(false);
  door.offer(row);
  door.say("private");
  await until(() => door.answers.length);
  expect(door.replies.size).toBe(0);
  disabled.child.kill("SIGTERM");
  expect(await disabled.ended).toBe(0);

  door.work = false;
  const older = start();
  await until(() => door.streams === 2);
  expect(door.requestedWork).toBe(true);
  door.offer(row);
  door.say("private again");
  await until(() => door.answers.length === 2);
  expect(door.replies.size).toBe(0);
  older.child.kill("SIGTERM");
  expect(await older.ended).toBe(0);

  door.work = true;
  await mkdir(join(home, ".claude"), { recursive: true });
  await writeFile(
    join(home, ".claude", ".credentials.json"),
    JSON.stringify({ claudeAiOauth: { accessToken: "invented" } }),
  );
  const line = start("--own-setup", "--web", "reader=http://127.0.0.1:1");
  await until(() => door.replies.has(row.run));
  expect(door.replies.get(row.run)).toEqual([
    { text: "Message 1", format: "md" },
  ]);
  const { args, text } = JSON.parse(
    await readFile(join(home, "last-run.json"), "utf8"),
  );
  expect(text).toBe("Member: group marker");
  expect(JSON.stringify(args)).not.toMatch(/zack|reader|WebFetch/i);
  expect(line.output()).not.toContain("group marker");
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 60000);

it("runs the first private topic message in its bound nested project", async () => {
  door.sessions = door.projects = true;
  door.chat = "private";
  const root = join(home, "work");
  const folder = join(root, "sample", "nested");
  await mkdir(folder, { recursive: true });
  await writeFile(join(home, "record"), "");
  const line = launchThreads("--projects", root);
  await until(() => snapshots().length);
  expect(snapshots()[0].caps).toContain("projects");
  const rows = async (parent?: string) =>
    (await liveAsk("projects", { page: 0, parent })).data?.items as {
      ref: string;
    }[];
  const [, first] = await rows();
  const [child] = await rows(first.ref);
  const thread = "19";
  const bind = () => liveAsk("bind", { thread, ref: child.ref });
  expect(await bind()).toMatchObject({
    ok: true,
    data: { name: "nested", ref: child.ref },
  });
  const id = topic(thread);
  const start = await attempt(id);
  expect(start).toMatchObject({ cwd: folder, resumed: false });
  expect(await bind()).toMatchObject({ ok: true });
  await release(id);
  await until(() => answered(id));
  expect(await liveAsk("status", { thread })).toMatchObject({
    data: { session: start.session },
  });
  expect(line.output()).not.toContain(folder);
}, 60_000);

it("goes on in another folder with the same conversation and says when /new leaves a lost one", async () => {
  door.sessions = door.projects = true;
  door.chat = "private";
  const root = join(home, "work");
  const folder = join(root, "sample");
  await mkdir(folder, { recursive: true });
  await writeFile(join(home, "record"), "");
  const line = launchThreads("--projects", root);
  await until(() => snapshots().length);
  const thread = "23";
  const say = async (text: string) => {
    const id = topic(thread, text);
    await until(() => answered(id));
    return { id, said: answered(id)?.text };
  };
  const first = await attempt((await say("One")).id);
  const { items } = (await liveAsk("projects", { page: 0, thread })).data as {
    items: { ref: string }[];
  };
  const go = (ref: string) => liveAsk("project", { thread, ref });
  expect(await go(items[1].ref)).toMatchObject({ data: { kept: true } });
  const second = await attempt((await say("Two")).id);
  expect(second).toMatchObject({
    session: first.session,
    resumed: true,
    cwd: folder,
  });
  // Both turns are in the one file that the conversation began with.
  const file = join(
    home,
    ".claude/projects",
    first.cwd.replace(/[^a-z0-9]/gi, "-"),
    `${first.session}.jsonl`,
  );
  expect((await readFile(file, "utf8")).split("\n").length).toBeGreaterThan(2);
  await rename(folder, join(home, "away"));
  expect((await say("Three")).said).toContain("cannot use the chosen project");
  expect(await go(items[0].ref)).toMatchObject({ data: { kept: true } });
  const back = await attempt((await say("Four")).id);
  expect(back).toMatchObject({ session: first.session, cwd: first.cwd });
  await rename(join(home, "away"), folder);
  expect(await go(items[1].ref)).toMatchObject({ ok: true });
  await rename(folder, join(home, "away"));
  expect((await say("/new")).said).toContain("goes on in my own folder");
  const fresh = await attempt((await say("Five")).id);
  expect(fresh).toMatchObject({ resumed: false, cwd: first.cwd });
  expect((await say("/new")).said).toContain("no longer know the old one");
  // It still knows the project's files, so the app gets nothing from it.
  const open = { session: first.session, all: true };
  expect(await liveAsk("open", open)).toMatchObject({ reason: "folder" });
  expect(await liveAsk("open", { ...open, own: true })).toMatchObject({
    ok: true,
  });
  const app = door.say("From the app");
  await until(() => answered(app));
  expect(answered(app)?.text).toContain("cannot use this");
  expect(line.output()).not.toContain(root);
}, 60_000);

it("offers project folders only to a server that knows them and forgets them on a new link", async () => {
  door.sessions = true;
  door.chat = "private";
  const root = join(home, "work");
  await mkdir(join(root, "sample"), { recursive: true });
  const line = launchThreads("--projects", root);
  await until(() => snapshots().length);
  expect(snapshots()[0].caps).toContain("folders");
  expect(snapshots()[0].caps).not.toContain("projects");
  expect(await liveAsk("projects", { page: 0 })).toMatchObject({ ok: true });
  expect(Object.keys((await localState()).projectRefs)).toHaveLength(2);
  door.linkId = "00000000-0000-4000-8000-000000000222";
  door.rename("new-handle");
  await vi.waitFor(async () =>
    expect((await localState()).projectRefs).toBeUndefined(),
  );
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 60_000);

const waitingCalls = () => snapshots().at(-1)?.approvals ?? [];
const waitingCall = async (text: string) => {
  await until(() => waitingCalls().some((call) => call.text === text));
  return waitingCalls().find((call) => call.text === text) ?? expect.fail();
};
const ran = (id: string) =>
  readFile(join(home, `${id}.ran`), "utf8").catch(() => "");
const permissions = (id: string) =>
  readFile(join(home, `${id}.permission`), "utf8").catch(() => "");
const said = (id: string) =>
  door.answers
    .filter((a) => a.replyTo === id)
    .map((a) => a.text)
    .join("\n");
const approvalLine = (...extra: string[]) => {
  door.chat = "private";
  door.sets = door.approvals = true;
  return launchThreads("--own-setup", "--approvals", ...extra);
};

it("runs a call once after Allow, across lost connections, and none after Deny or Stop", async () => {
  door.sessions = true;
  const project = join(home, "work", "Sample");
  await mkdir(project, { recursive: true });
  await writeFile(join(home, "record"), "");
  const line = approvalLine("--projects", join(home, "work"));
  await until(() => snapshots().length);
  expect(
    await liveAsk("folder", { thread: "2", name: "Sample" }),
  ).toMatchObject({ ok: true });
  const first = topic("1", "Run: make one\nRun: make two");
  const call = await waitingCall("make one");
  expect(waitingCalls()).toEqual([
    {
      id: call.id,
      run: first,
      tool: "Bash",
      text: "make one",
      folder: "Agent's own folder",
      until: expect.any(String),
    },
  ]);
  // Another topic waits at the same time and is stopped.
  const stopped = topic("2", `Run: make ${project}/three`);
  expect(await waitingCall("make \u2026/Sample/three")).toMatchObject({
    run: stopped,
    folder: "Sample",
  });
  door.event(stopped);
  await until(() => answered(stopped));
  await until(() => waitingCalls().length === 1);
  // The card is still there after the connection was lost.
  const before = snapshots().length;
  door.drop();
  await until(() => snapshots().length > before);
  expect(snapshots()[before].approvals).toEqual([call]);
  expect(await permissions(first)).toBe("");
  // Unknown ids and repeats change nothing.
  door.approve(crypto.randomUUID(), "allow");
  for (const answer of ["allow", "deny", "allow"])
    door.approve(call.id, answer);
  const next = await waitingCall("make two");
  door.approve(call.id, "allow");
  expect(waitingCalls()).toHaveLength(1);
  door.approve(next.id, "deny");
  // The note about the refusal comes after the answer, in its own message.
  await until(() => said(first).includes("\n"));
  expect(await ran(first)).toBe("make one\n");
  expect(await permissions(first)).toContain("did not allow this call");
  expect(said(first)).toBe(
    "Done\nA tool did not get permission, so it did not run.",
  );
  expect(await ran(stopped)).toBe("");
  await until(() => !waitingCalls().length);
  // The answer to an unknown word is no.
  const odd = topic("1", "Run: make four");
  door.approve((await waitingCall("make four")).id, "maybe");
  await until(() => answered(odd));
  expect(await ran(odd)).toBe("");
  expect(line.output()).not.toContain("make ");
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 60_000);

it("asks again after a kill, and the old answer allows nothing", async () => {
  const first = approvalLine();
  const id = topic("1", "Run: make one");
  const call = await waitingCall("make one");
  first.child.kill("SIGKILL");
  await first.ended;
  const before = snapshots().length;
  const line = approvalLine();
  await until(() =>
    snapshots()
      .slice(before)
      .some((state) => state.approvals),
  );
  const again = await waitingCall("make one");
  expect(again.id).not.toBe(call.id);
  door.approve(call.id, "allow");
  await new Promise((resolve) => setTimeout(resolve, 200));
  expect(await ran(id)).toBe("");
  door.approve(again.id, "allow");
  await until(() => answered(id));
  expect(await ran(id)).toBe("make one\n");
  line.child.kill("SIGTERM");
  expect(await line.ended).toBe(0);
}, 60_000);

it.each(["switch", "server", "bot", "app"])(
  "refuses as before without the %s for approvals",
  async (missing) => {
    door.chat = missing === "app" ? undefined : "private";
    door.sets = true;
    door.approvals = missing !== "server";
    door.oldBot = missing === "bot";
    door.pushesApprovals = missing === "switch";
    const line = launchThreads(
      "--own-setup",
      ...(missing === "switch" ? [] : ["--approvals"]),
    );
    await until(() => snapshots().length);
    expect(door.requestedApprovals).toBe(missing !== "switch");
    const id = topic("1", "Run: make one");
    await until(() => answered(id));
    expect(await ran(id)).toBe("");
    expect(await attempt(id)).toMatchObject({
      own: missing !== "app",
      host: missing === "bot",
    });
    // A closed turn has no such tool, so it says nothing about it.
    // It comes after the answer, in its own message.
    if (missing !== "app")
      await until(() =>
        said(id).includes(
          missing === "bot"
            ? "did not get permission"
            : "cannot take approvals",
        ),
      );
    line.child.kill("SIGTERM");
    expect(await line.ended).toBe(0);
  },
  60_000,
);
