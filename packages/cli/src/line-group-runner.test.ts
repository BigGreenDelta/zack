import {
  chmod,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  realpath,
  rename,
  stat,
  symlink,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { beforeEach, expect, it, vi } from "vitest";
import { AgentFailed } from "./line-agents.ts";
import { openLineFiles } from "./line-files.ts";
import type { GroupProgram } from "./line-group-claude.ts";
import { groupRunner } from "./line-group-runner.ts";
import { childOwner, LineStore } from "./line-state.ts";

const link = crypto.randomUUID();
const key = `${link}:5`;
let folder: string;
let home: string;
let store: LineStore;
let abort: AbortController;
let program: GroupProgram;
let runs: Parameters<GroupProgram>[0][];
const log = vi.fn();
const fail = vi.fn();
const job = (thread: string | null = "5") => ({
  run: crypto.randomUUID(),
  link,
  thread,
  prompt: "private marker",
  instruction: "group",
  reply: vi.fn(async () => {}),
});

beforeEach(async () => {
  const root = await mkdtemp(join(tmpdir(), "groups-"));
  folder = join(root, "agent");
  home = join(root, "state");
  await mkdir(folder);
  store = await LineStore.open(home);
  abort = new AbortController();
  runs = [];
  log.mockClear();
  fail.mockClear();
  program = async (input) => {
    await input.beforeInput?.(process.pid);
    // A listener that starts after a crash waits for this child.
    expect(store.data.children[input.session.id].pid).toBe(process.pid);
    await input.onSession(input.session.id);
    return "answer";
  };
});
function open(projects?: string, minutes = 1) {
  return groupRunner(
    { folder, home, store, projects, signal: abort.signal, minutes, log, fail },
    (config) => async (input) => {
      expect(config).toBe(join(home, "claude-groups"));
      runs.push({ ...input, cwd: await realpath(input.cwd) });
      return program(input);
    },
  );
}

it("keeps each group session out of the private library, queue and resets", async () => {
  await store.useProgram("Claude Code");
  const privateId = store.session("5").id;
  const first = await open();
  first?.enqueue(job());
  first?.enqueue(job(null));
  await first?.settled();
  const group = store.data.groups[key];
  expect(group).toEqual({ id: expect.any(String), started: true });
  expect(group.id).not.toBe(privateId);
  expect(store.data.groups[`${link}:main`].id).not.toBe(group.id);
  expect(store.data.library).toEqual({});
  const path = join(home, "state.json");
  expect(await readFile(path, "utf8")).not.toContain("private marker");
  for (const directory of [
    `${folder}-groups`,
    join(`${folder}-groups`, link),
    join(`${folder}-groups`, link, "5"),
    join(home, "claude-groups"),
  ])
    expect((await stat(directory)).mode & 0o777).toBe(0o700);
  store = await LineStore.open(home);
  expect(store.session("5").id).toBe(privateId);
  await store.freshSession("5");
  expect(store.session("5").id).not.toBe(privateId);
  const again = await open();
  again?.enqueue(job());
  await again?.settled();
  expect(runs.at(-1)).toMatchObject({
    session: group,
    cwd: join(`${folder}-groups`, link, "5"),
  });
  expect(store.data.children).toEqual({});
  expect(fail).not.toHaveBeenCalled();
});

it("uses two slots, skips a busy topic and holds it until delivery", async () => {
  const runner = await open();
  const first = job(),
    same = job(),
    second = { ...job(), link: crypto.randomUUID() },
    third = job("6");
  const a = Promise.withResolvers<void>(),
    b = Promise.withResolvers<void>();
  first.reply.mockImplementation(() => a.promise);
  second.reply.mockImplementation(() => b.promise);
  for (const next of [first, first, same, second, third]) runner?.enqueue(next);
  await vi.waitFor(() => expect(second.reply).toHaveBeenCalled());
  await vi.waitFor(() => expect(first.reply).toHaveBeenCalled());
  expect(runs).toHaveLength(2);
  expect(runs[0].session.id).not.toBe(runs[1].session.id);
  b.resolve();
  await vi.waitFor(() => expect(third.reply).toHaveBeenCalled());
  expect(same.reply).not.toHaveBeenCalled();
  a.resolve();
  await runner?.settled();
  runner?.enqueue(first);
  await runner?.settled();
  expect(runs).toHaveLength(4);
  expect(runs[3].session).toEqual(store.data.groups[key]);
  expect(same.reply).toHaveBeenCalledOnce();
});

it("leaves waiting work on the server and waits for a surviving child", async () => {
  const runner = await open();
  const waiting = job();
  const id = crypto.randomUUID();
  await store.change((data) => {
    data.groups[key] = { id, started: true };
    data.children[id] = childOwner(process.ppid);
  });
  runner?.enqueue(job());
  runner?.enqueue(waiting);
  runner?.disconnect();
  await new Promise((resolve) => setTimeout(resolve, 220));
  expect(runs).toHaveLength(0);
  delete store.data.children[id];
  await runner?.settled();
  expect(runs).toHaveLength(1);
  runner?.enqueue(waiting);
  await runner?.settled();
  expect(runs).toHaveLength(2);
  expect(runs[0].session.id).toBe(id);
});

it("restarts a lost session once and remembers the replacement", async () => {
  const runner = await open();
  runner?.enqueue(job());
  await runner?.settled();
  const next = job();
  const original = program;
  program = async (input) => {
    if (input.session.started) throw new AgentFailed("listener.codexLost");
    return original(input);
  };
  runner?.enqueue(next);
  await runner?.settled();
  expect(runs[2].session.id).not.toBe(runs[0].session.id);
  expect(next.reply).toHaveBeenCalledWith({ text: "answer", restarted: true });
  expect(store.data.groups[key].id).toBe(runs[2].session.id);
});

it("times out without returning diagnostics", async () => {
  const runner = await open(undefined, 0.002);
  program = async ({ signal }) =>
    new Promise((_, reject) => {
      signal.addEventListener("abort", () =>
        reject(new Error("private marker")),
      );
    });
  const turn = job();
  runner?.enqueue(turn);
  await runner?.settled();
  expect(turn.reply).toHaveBeenCalledWith({ failure: "timeout" });
  expect(JSON.stringify(log.mock.calls)).not.toContain("private marker");
});

it("refuses overlap either way, links and unsafe path components", async () => {
  const groups = `${folder}-groups`;
  expect(await open(join(folder, ".."))).toBeUndefined();
  expect(await open(groups)).toBeUndefined();
  expect(await open(join(groups, "project"))).toBeUndefined();
  expect(log).toHaveBeenCalledTimes(3);
  const runner = await open();
  await symlink(folder, join(groups, link), "dir");
  const turn = job();
  runner?.enqueue(turn);
  runner?.enqueue(job("../other"));
  runner?.enqueue({ ...job(), link: "../agent" });
  await runner?.settled();
  expect(turn.reply).toHaveBeenCalledWith({ failure: "program" });
  expect(runs).toHaveLength(0);
  expect(store.data.groups).toEqual({});
});

it("does not use a personal configuration as the group configuration", async () => {
  vi.stubEnv("CLAUDE_CONFIG_DIR", join(home, "claude-groups"));
  try {
    expect(await open()).toBeUndefined();
    expect(log).toHaveBeenCalledTimes(1);
  } finally {
    vi.unstubAllEnvs();
  }
});

it("cleans only recorded topic folders and unlinks entries without following them", async () => {
  const runner = await open();
  const other = crypto.randomUUID();
  runner?.links([link, other]);
  runner?.enqueue(job());
  runner?.enqueue(job(null));
  runner?.enqueue({ ...job(), link: other });
  await runner?.settled();
  const groups = `${folder}-groups`;
  const parent = join(groups, link);
  await writeFile(join(folder, "keep"), "outside");
  await symlink(folder, join(parent, "5", "redirect"), "dir");
  await mkdir(join(parent, "5", "nested"));
  await writeFile(join(parent, "5", "nested", "message"), "inside");
  await mkdir(join(parent, "9"));
  await writeFile(join(parent, "9", "keep"), "unrecorded");
  expect(Object.keys(store.data.groupFolders[link].topics).sort()).toEqual([
    "5",
    "main",
  ]);
  store = await LineStore.open(home);
  const again = await open();
  again?.links([other]);
  await again?.settled();
  for (const name of ["5", "main"])
    await expect(stat(join(parent, name))).rejects.toMatchObject({
      code: "ENOENT",
    });
  expect(await readFile(join(folder, "keep"), "utf8")).toBe("outside");
  expect(await readFile(join(parent, "9", "keep"), "utf8")).toBe("unrecorded");
  expect(Object.keys(store.data.groups)).toEqual([`${other}:5`]);
  expect(Object.keys(store.data.groupFolders)).toEqual([other]);
  expect((await stat(join(groups, other, "5"))).isDirectory()).toBe(true);
  expect(fail).not.toHaveBeenCalled();
});

it.each(["root", "parent", "topic", "replacement", "preexisting"])(
  "spares a %s outside the folder record",
  async (which) => {
    const runner = await open();
    const root = `${folder}-groups`;
    const parent = join(root, link);
    const path = join(parent, "5");
    if (which === "preexisting") await mkdir(path, { recursive: true });
    runner?.enqueue(job());
    await runner?.settled();
    expect(runs.length).toBe(1);
    if (which !== "preexisting") {
      const target =
        which === "root" ? root : which === "parent" ? parent : path;
      await rename(target, `${target}.old`);
      if (which === "replacement") await mkdir(target);
      else await symlink(folder, target, "dir");
      await mkdir(path, { recursive: true });
    }
    await writeFile(join(path, "keep"), "private marker");
    runner?.links([]);
    await runner?.settled();
    expect(await readFile(join(path, "keep"), "utf8")).toBe("private marker");
    expect(store.data.groups).toEqual({});
    expect(fail).not.toHaveBeenCalled();
    expect(JSON.stringify(log.mock.calls)).not.toContain("private marker");
  },
);

it("drops the queue and waits for the child to finish before removing a link", async () => {
  const runner = await open();
  const first = job(),
    second = job();
  const ended = Promise.withResolvers<void>();
  const started = Promise.withResolvers<void>();
  program = async (input) => {
    await input.beforeInput?.(process.pid);
    await input.onSession(input.session.id);
    started.resolve();
    await ended.promise;
    return "not delivered";
  };
  runner?.enqueue(first);
  runner?.enqueue(second);
  await started.promise;
  runner?.links([]);
  expect(runs[0].signal.aborted).toBe(true);
  const parent = join(`${folder}-groups`, link);
  expect((await stat(parent)).isDirectory()).toBe(true);
  ended.resolve();
  await runner?.settled();
  expect(runs).toHaveLength(1);
  expect(first.reply).not.toHaveBeenCalled();
  expect(second.reply).not.toHaveBeenCalled();
  await expect(stat(parent)).rejects.toMatchObject({ code: "ENOENT" });
  expect(store.data.groups).toEqual({});
  expect(store.data.children).toEqual({});
});

it("holds cleanup across restart while a saved child lives", async () => {
  const runner = await open();
  runner?.enqueue(job());
  await runner?.settled();
  const id = store.data.groups[key].id;
  await store.change((data) => {
    data.children[id] = childOwner(process.ppid);
  });
  store = await LineStore.open(home);
  const again = await open();
  again?.links([]);
  const parent = join(`${folder}-groups`, link);
  await new Promise((resolve) => setTimeout(resolve, 230));
  expect((await stat(parent)).isDirectory()).toBe(true);
  delete store.data.children[id];
  await again?.settled();
  await expect(stat(parent)).rejects.toMatchObject({ code: "ENOENT" });
  expect(store.data.groups).toEqual({});
});

it.skipIf(process.platform === "win32")(
  "tries a failed removal again and stops once the folder is gone",
  async () => {
    const runner = await open();
    runner?.enqueue(job());
    await runner?.settled();
    const parent = join(`${folder}-groups`, link);
    const locked = join(parent, "5", "locked");
    await mkdir(locked);
    await writeFile(join(locked, "message"), "inside");
    await chmod(locked, 0o500);
    runner?.links([]);
    await runner?.settled();
    await chmod(locked, 0o700);
    expect(Object.keys(store.data.groupFolders)).toEqual([link]);
    expect(store.data.groups).toEqual({});
    runner?.links([]);
    await runner?.settled();
    await expect(stat(parent)).rejects.toMatchObject({ code: "ENOENT" });
    expect(store.data.groupFolders).toEqual({});
    expect(log).toHaveBeenCalledTimes(1);
    // Removed by hand: nothing to try again.
    program = async () => "answer";
    runner?.links([link]);
    runner?.enqueue(job());
    await runner?.settled();
    await rename(parent, `${parent}.old`);
    runner?.links([]);
    await runner?.settled();
    expect(store.data.groupFolders).toEqual({});
    expect(log).toHaveBeenCalledTimes(1);
  },
);

it("starts no turn for a removed link and leaves a parent it did not make", async () => {
  const parent = join(`${folder}-groups`, link);
  const runner = await open();
  await mkdir(parent);
  runner?.enqueue(job());
  await runner?.settled();
  runner?.links([]);
  const late = job();
  runner?.enqueue(late);
  await runner?.settled();
  expect(runs).toHaveLength(1);
  expect(late.reply).not.toHaveBeenCalled();
  expect(await readdir(parent)).toEqual([]);
});

it("remembers a new conversation asked for before the program has started", async () => {
  const runner = await open();
  runner?.enqueue(job());
  // The first turn has no saved session yet.
  await runner?.fresh(link, "5");
  runner?.enqueue(job());
  await runner?.settled();
  expect(runs).toHaveLength(2);
  expect(runs[1].session.id).not.toBe(runs[0].session.id);
});

it("recovers only marked job folders after a kill and waits for the old child", async () => {
  const first = await open();
  await first?.settled();
  const root = `${folder}-groups`;
  const files = await openLineFiles(root, home);
  const before = await files.start();
  const during = await files.start();
  const id = during.name.slice(5);
  const unknown = join(root, `turn-${crypto.randomUUID()}`);
  await mkdir(unknown);
  await writeFile(join(unknown, "keep"), "outside");
  await writeFile(join(root, during.name, "job"), "temporary");
  await store.change((data) => {
    data.children[id] = childOwner(process.ppid);
  });
  store = await LineStore.open(home);
  const again = await open();
  const next = {
    ...job(),
    notification: {
      private: false,
      profile: "group" as const,
      expires: Date.now() + 60000,
    },
  };
  again?.enqueue(next);
  await new Promise((resolve) => setTimeout(resolve, 230));
  expect(runs).toEqual([]);
  expect(await readFile(join(root, during.name, "job"), "utf8")).toBe(
    "temporary",
  );
  delete store.data.children[id];
  await again?.settled();
  expect(next.reply).toHaveBeenCalledOnce();
  expect(runs[0].session.id).not.toBe(id);
  expect(await readdir(root)).toEqual([unknown.split(/[/\\]/).at(-1)]);
  for (const turn of [before, during])
    await expect(stat(join(home, turn.name))).rejects.toMatchObject({
      code: "ENOENT",
    });
});

it("drops queued and running jobs on expiry without leaking a partial result", async () => {
  const runner = await open();
  const running = Promise.withResolvers<void>();
  program = async (input) => {
    running.resolve();
    await new Promise((resolve) =>
      input.signal.addEventListener("abort", resolve, { once: true }),
    );
    return "late";
  };
  const one = {
    ...job(),
    notification: {
      private: false,
      profile: "group" as const,
      expires: Date.now() + 500,
    },
  };
  const two = {
    ...job(),
    notification: {
      private: false,
      profile: "group" as const,
      expires: Date.now() + 500,
    },
  };
  runner?.enqueue(one);
  await running.promise;
  runner?.enqueue(two);
  await runner?.settled();
  expect(runs).toHaveLength(1);
  expect(one.reply).not.toHaveBeenCalled();
  expect(two.reply).not.toHaveBeenCalled();
  expect(await readdir(`${folder}-groups`)).toEqual([]);
});
