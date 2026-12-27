import {
  mkdir,
  mkdtemp,
  readFile,
  realpath,
  stat,
  symlink,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { beforeEach, expect, it, vi } from "vitest";
import { AgentFailed } from "./line-agents.ts";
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
