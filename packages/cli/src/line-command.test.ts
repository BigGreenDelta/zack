import { type ChildProcess, spawn } from "node:child_process";
import {
  chmod,
  mkdir,
  mkdtemp,
  readdir,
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
    const install = zack(
      "line",
      "install",
      "--agent",
      "claude",
      "--parallel=8",
      "--no-chores",
    );
    expect(await install.ended, install.output()).toBe(0);
    const unit = await readFile(
      join(home, ".config/systemd/user/zack-line-default.service"),
      "utf8",
    );
    expect(unit).toContain(`"--program=${join(home, "bin", "claude")}"`);
    expect(unit).toContain('"--no-chores"');
    expect(unit).toContain('"--parallel=8"');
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

const launchThreads = () => {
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
  expect(running()?.caps).toEqual(["threads"]);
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
  const id = "00000000-0000-4000-8000-000000000200";
  const bytes = Buffer.from("private bytes");
  door.inputs.set(id, bytes);
  door.broken.push({ path: "files/answer", how: "holdReceipt" });
  const file = door.say("File attachment.", {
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
  expect(door.answers.filter((a) => a.ref === `${file}.file`)).toHaveLength(1);
  expect((await attempt(after)).session).toBe((await attempt(file)).session);
  again.child.kill("SIGTERM");
  expect(await again.ended).toBe(0);
}, 60_000);
