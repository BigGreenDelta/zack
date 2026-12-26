import { mkdtemp, readFile, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { type Door, startDoor } from "../test/line-door.ts";
import { AgentFailed, type RunInput } from "./line-agents.ts";
import { type lineTimings, runLine } from "./line-listener.ts";
import { LineStore } from "./line-state.ts";

const quick = {
  // Long: the door sends no heartbeat, and a slow machine is not a dead line.
  silent: 60_000,
  check: 20,
  retry: 10,
  retryMax: 40,
  slowDown: 30,
  gather: 50,
  steady: 100,
};
let door: Door;
let home: string;
let runs: RunInput[];
let reply: (input: RunInput) => Promise<string> | string;
let stops: (() => Promise<unknown>)[];

beforeEach(async () => {
  door = await startDoor();
  home = join(await mkdtemp(join(tmpdir(), "line-")), "state");
  runs = [];
  stops = [];
  reply = (input) => `Answer to: ${input.prompt}`;
});
afterEach(async () => {
  for (const stop of stops) await stop();
  await door.stop();
});

async function start(
  options: {
    home?: string;
    take?: boolean;
    minutes?: number;
    token?: string;
    timings?: Partial<typeof lineTimings>;
  } = {},
) {
  const controller = new AbortController();
  const at = options.home ?? home;
  const store = await LineStore.open(at);
  const log: string[] = [];
  const ended = runLine({
    store,
    home: at,
    agent: {
      name: "Stand-in",
      run: async (input) => {
        runs.push(input);
        const answer = await reply(input);
        await input.onSession(input.session.id);
        return answer;
      },
    },
    minutes: options.minutes ?? 15,
    take: options.take,
    credentials: async () => ({
      url: door.url,
      token: options.token ?? door.token,
    }),
    recheck: async () => false,
    signal: controller.signal,
    log: (line) => log.push(line),
    timings: { ...quick, ...options.timings },
  }).then(
    () => undefined,
    (error: Error) => error,
  );
  const stop = () => {
    controller.abort();
    return ended;
  };
  stops.push(stop);
  return { store, stop, ended, log };
}
const until = (check: () => unknown) =>
  vi.waitFor(() => expect(check()).toBeTruthy(), {
    timeout: 15_000,
    interval: 5,
  });
const texts = () => door.answers.map((a) => a.text);
/** Never ends by itself, like an agent that thinks. */
const forever = ({ signal }: RunInput) =>
  new Promise<string>((_, reject) => {
    // The time can be up before the run begins.
    if (signal.aborted) return reject(signal.reason);
    signal.addEventListener("abort", () => reject(signal.reason));
  });
const settled = () => new Promise((resolve) => setTimeout(resolve, 120));

it("answers a message from before its start once, and not again after a restart", async () => {
  const id = door.say("What is on my list?");
  const first = await start();
  await until(() => door.answers.length === 1);
  expect(door.answers[0]).toMatchObject({
    text: "Answer to: What is on my list?",
    ref: `${id}.1`,
    replyTo: id,
  });
  await first.stop();
  door.say("And now?");
  await start();
  await until(() => door.answers.length === 2);
  await settled();
  expect(runs.map((r) => r.prompt)).toEqual([
    "What is on my list?",
    "And now?",
  ]);
});

it("keeps a private state without the text of answered messages", async () => {
  door.say("My secret plan");
  await start();
  await until(() => door.answers.length === 1);
  const path = join(home, "state.json");
  await vi.waitFor(
    async () =>
      expect(JSON.parse(await readFile(path, "utf8")).outbox).toEqual([]),
    { timeout: 15_000 },
  );
  expect(await readFile(path, "utf8")).not.toContain("secret");
  expect((await stat(path)).mode & 0o777).toBe(0o600);
  expect((await stat(home)).mode & 0o777).toBe(0o700);
});

it("writes a message down, confirms it, and only then runs it", async () => {
  let onDisk = "";
  reply = async () => {
    onDisk = await readFile(join(home, "state.json"), "utf8");
    expect(door.taken()).toHaveLength(1);
    return "ok";
  };
  door.say("Hello");
  await start();
  await until(() => door.answers.length === 1);
  expect(onDisk).toContain("Hello");
  expect(texts()).toEqual(["ok"]);
});

it("takes up a message again after a crash between confirming and answering", async () => {
  reply = forever;
  const id = door.say("Make a task");
  const crashed = await start();
  await until(() => runs.length === 1);
  await crashed.stop();
  expect(door.taken()).toEqual([id]);
  expect(door.answers).toEqual([]);
  // Zack does not send it again: the disk has it.
  door.forget();
  reply = () => "Done.";
  await start();
  await until(() => door.answers.length === 1);
  expect(runs[1].prompt).toMatch(/cut off[\s\S]*Make a task$/);
  expect(runs[1].session.id).toBe(runs[0].session.id);
  await settled();
  expect(runs).toHaveLength(2);
});

it("gives up on a message that was cut off three times", async () => {
  reply = forever;
  door.say("Crash");
  for (let i = 1; i <= 3; i += 1) {
    const line = await start();
    await until(() => runs.length === i);
    await line.stop();
  }
  await start();
  await until(() => door.answers.length === 1);
  expect(texts()[0]).toContain("cut off three times");
  expect(runs).toHaveLength(3);
});

it("gives up on an old message that was cut off three times, and answers the rest", async () => {
  reply = forever;
  const at = new Date(Date.now() - 25 * 60 * 60_000).toISOString();
  const id = door.say("Old crash", { at });
  for (let i = 1; i <= 3; i += 1) {
    const line = await start();
    await until(() => runs.length === i);
    await line.stop();
  }
  reply = () => "Listed.";
  door.say("Old, but new here", { at });
  await start();
  await until(() => door.answers.length === 2);
  expect(door.answers[0]).toMatchObject({ replyTo: id });
  expect(texts()[0]).toContain("cut off three times");
  expect(texts()[1]).toBe("Listed.");
  expect(runs[3].prompt).not.toContain("Old crash");
});

it("speaks the language of its person, also before it is connected", async () => {
  door.language = "de";
  const line = await start();
  await until(() => door.connected());
  door.say("/stop");
  await until(() => door.answers.length === 1);
  expect(texts()[0]).toBe("Es läuft gerade nichts.");
  await line.stop();
  expect((await LineStore.open(home)).data.language).toBe("de");
});

it("takes an answer that is not Zack's own for a lost connection", async () => {
  door.away = 404;
  const line = await start();
  await until(() => door.calls.length >= 3);
  expect(line.log[0]).toMatch(/connection lost.*HTTP 404/);
  door.away = undefined;
  await until(() => door.connected());
  reply = () => {
    door.away = 403;
    return "Kept.";
  };
  door.say("Hello");
  const tries = () => door.calls.filter((c) => c.path === "answer").length;
  await until(() => tries() >= 3);
  door.away = undefined;
  await until(() => door.answers.length === 1);
  expect(texts()).toEqual(["Kept."]);
  // Said once, not at every try.
  const held = line.log.filter((one) => one.startsWith("could not send"));
  expect(held[0]).toMatch(/^could not send an answer, trying again.*HTTP 403/);
  expect(held.length).toBeLessThan(3);
});

it("ends when Zack itself says that there is no such door", async () => {
  door.refuse = { status: 404, reason: undefined };
  const line = await start();
  expect((await line.ended)?.message).toContain("has no Telegram line");
});

it("connects again after a lost connection and gets what came meanwhile", async () => {
  await start();
  await until(() => door.connected());
  door.drop();
  door.say("While away");
  await until(() => door.answers.length === 1);
  expect(door.streams).toBeGreaterThan(1);
});

it("counts a connection without a sound as dead", async () => {
  door.silent = true;
  const line = await start({ timings: { silent: 300 } });
  await until(() => door.streams >= 1);
  const before = door.streams;
  door.silent = false;
  await until(() => door.streams > before);
  door.say("Awake?");
  await until(() => door.answers.length === 1);
  expect(line.log.some((l) => l.includes("connection lost"))).toBe(true);
});

it("confirms a message that comes twice again, but runs it once", async () => {
  await start();
  await until(() => door.connected());
  const id = door.say("Once");
  await until(() => door.answers.length === 1);
  const before = door.calls.filter((c) => c.path === "taken").length;
  door.again(id);
  await until(
    () => door.calls.filter((c) => c.path === "taken").length > before,
  );
  await settled();
  expect(runs).toHaveLength(1);
  expect(door.answers).toHaveLength(1);
});

it.each(["before", "after"] as const)(
  "repeats a confirmation and an answer that broke %s they counted",
  async (how) => {
    door.broken = [
      { path: "taken", how },
      { path: "answer", how },
      { path: "answer", how: "slow_down" },
    ];
    door.say("Hello");
    await start();
    await until(() => door.answers.length === 1 && !door.broken.length);
    await settled();
    expect(runs).toHaveLength(1);
    expect(door.answers).toHaveLength(1);
  },
);

it("answers one after the other, while /stop ends the running one at once", async () => {
  reply = (input) =>
    input.prompt === "Long" ? forever(input) : `Answer to: ${input.prompt}`;
  await start();
  await until(() => door.connected());
  door.say("Long");
  await until(() => runs.length === 1);
  door.say("/stop");
  door.say("Next");
  await until(() => door.answers.length === 2);
  expect(runs[0].signal.aborted).toBe(true);
  expect(texts()).toEqual([
    "Stopped. Parts may be done already.",
    "Answer to: Next",
  ]);
  door.say("/stop");
  await until(() => door.answers.length === 3);
  expect(texts()[2]).toBe("Nothing is running.");
});

it("takes the messages that wait out of the queue with /stop", async () => {
  reply = (input) =>
    input.prompt === "Long" ? forever(input) : `Answer to: ${input.prompt}`;
  await start();
  await until(() => door.connected());
  door.say("Long");
  door.say("Second");
  door.say("/new");
  door.say("Third");
  await until(() => runs.length === 1);
  await settled();
  door.say("/stop");
  door.say("After it");
  await until(() => door.answers.length === 3);
  await settled();
  expect(runs.map((r) => r.prompt)).toEqual(["Long", "After it"]);
  expect(texts()).toEqual([
    "Stopped, and what was waiting will not be done either. Parts may be done already.",
    "New conversation. I no longer know the old one.",
    "Answer to: After it",
  ]);
});

it("does not run a message that was stopped while the listener was away", async () => {
  door.say("Do not do this");
  // Confirming is held up, so both are there before anything can run.
  door.confirmOnly = door.say("/stop");
  await start();
  await until(() => door.answers.length === 1);
  await settled();
  expect(texts()).toEqual(["Stopped. What was waiting will not be done."]);
  expect(runs).toEqual([]);
});

it("makes one question of a long text that arrives in pieces", async () => {
  const at = (ms: number) => new Date(Date.now() - 60_000 + ms).toISOString();
  const long = "rose ".repeat(799).trim();
  await start({ timings: { gather: 1_000 } });
  await until(() => door.connected());
  door.say(long, { at: at(0) });
  door.say("the end of it", { at: at(300) });
  await new Promise((resolve) => setTimeout(resolve, 30));
  door.say(`${long}?`, { at: at(600) });
  const last = door.say("What do you think?", { at: at(900) });
  door.say("Something else", { at: at(9_000) });
  await until(() => door.answers.length >= 2);
  await settled();
  expect(runs.map((r) => r.prompt)).toEqual([
    [long, "the end of it", `${long}?`, "What do you think?"].join("\n"),
    "Something else",
  ]);
  expect(door.answers[0].replyTo).toBe(last);
});

it("stops a long text while it waits for the rest", async () => {
  await start({ timings: { gather: 1_000 } });
  await until(() => door.connected());
  door.say("rose ".repeat(700));
  await until(() => door.taken().length === 1);
  door.say("/stop");
  await until(() => door.answers.length === 1);
  await new Promise((resolve) => setTimeout(resolve, 1_300));
  expect(texts()).toEqual(["Stopped. What was waiting will not be done."]);
  expect(runs).toEqual([]);
});

it("connects again at once after a good connection, but not in a tight loop", async () => {
  const line = await start({
    timings: { retry: 60_000, retryMax: 60_000, steady: 1_000 },
  });
  // The listener's own word: its time starts here, not at the door.
  await until(() => line.log.some((l) => l.startsWith("listening")));
  await new Promise((resolve) => setTimeout(resolve, 1_100));
  door.drop();
  await until(() => door.streams === 2);
  // This one ended as soon as it was made: now it waits.
  door.drop();
  await settled();
  expect(door.streams).toBe(2);
});

it("starts a new conversation with /new and keeps one until then", async () => {
  await start();
  door.say("One");
  door.say("Two");
  door.say("/new");
  door.say("Three");
  await until(() => door.answers.length === 4);
  const [one, two, three] = runs.map((r) => r.session);
  expect(one.started).toBe(false);
  expect(two).toEqual({ id: one.id, started: true });
  expect(three.id).not.toBe(one.id);
  expect(three.started).toBe(false);
});

it("sends a long answer in parts and in order", async () => {
  const paragraphs = Array.from({ length: 30 }, (_, i) =>
    `${i} ${"word ".repeat(80)}`.trim(),
  );
  reply = () => paragraphs.join("\n\n");
  const id = door.say("Tell me all");
  await start();
  await until(() => door.answers.length === 4);
  expect(texts().every((t) => t.length < 4_000)).toBe(true);
  expect(texts().join("\n\n")).toBe(paragraphs.join("\n\n"));
  expect(door.answers.map((a) => a.ref)).toEqual(
    [1, 2, 3, 4].map((n) => `${id}.${n}`),
  );
});

it("lists messages from more than a day ago instead of running them", async () => {
  const at = new Date(Date.now() - 25 * 60 * 60_000).toISOString();
  door.say("Buy milk", { at });
  door.say("/stop", { at });
  door.say("Water the plants", { at });
  // All are there before anything can run.
  door.confirmOnly = door.say("Hello");
  await start();
  await until(() => door.answers.length === 2);
  expect(runs).toHaveLength(2);
  expect(runs[0].prompt).toMatch(
    /more than 24 hours old\. Do not carry them out[\s\S]*Buy milk[\s\S]*Water the plants/,
  );
  expect(runs[0].prompt).not.toContain("/stop");
  expect(runs[1].prompt).toBe("Hello");
});

it("hands over the message a person replied to", async () => {
  door.say("Yes, that one", { replyTo: { id: "x", text: "Red\nor blue?" } });
  await start();
  await until(() => runs.length === 1);
  expect(runs[0].prompt).toBe("> Red\n> or blue?\n\nYes, that one");
});

it("tells the person in one sentence when a run fails, and goes on", async () => {
  reply = (input) => {
    if (input.prompt === "Fail")
      throw new AgentFailed("listener.programFailed", "why");
    if (input.prompt === "Missing") throw new Error("spawn ENOENT");
    return input.prompt === "Quiet" ? "" : "Fine.";
  };
  for (const text of ["Fail", "Missing", "Quiet", "Go"]) door.say(text);
  const line = await start();
  await until(() => door.answers.length === 4);
  expect(texts()).toEqual([
    expect.stringContaining("my program ended with an error"),
    expect.stringContaining("could not be started"),
    expect.stringContaining("without an answer in words"),
    "Fine.",
  ]);
  expect(line.log).toContain("failed: why");
});

it("ends a run that takes too long", async () => {
  reply = forever;
  door.say("Hang");
  await start({ minutes: 0.001 });
  await until(() => door.answers.length === 1);
  expect(texts()[0]).toMatch(/^I stopped after 0\.001 minutes/);
});

it("does not start beside another listener, and can take its place", async () => {
  const first = await start();
  await until(() => door.connected());
  const second = await start({ home: `${home}-2` });
  expect((await second.ended)?.message).toBe(
    "Another zack line is already listening for this agent.",
  );
  await start({ home: `${home}-3`, take: true });
  expect((await first.ended)?.message).toContain("took over");
});

it.each([
  ["a sign-in that ended", { token: "old" }, undefined, "sign-in"],
  ["a connection that may only read", {}, "read_only", "may only read"],
  ["a sign-in that is no agent", {}, "not_agent", "Only an agent"],
])("stops with one sentence for %s", async (_, options, reason, sentence) => {
  if (reason) door.refuse = { status: 403, reason };
  const line = await start(options);
  expect((await line.ended)?.message).toContain(sentence);
  expect(door.calls).toHaveLength(1);
});

it("writes no message or answer into its log", async () => {
  door.say("Private words");
  reply = () => "Private answer";
  const line = await start();
  await until(() => door.answers.length === 1);
  expect(line.log.join("\n")).not.toContain("Private");
});

it("updates line status on the same stream when its agent is renamed", async () => {
  const { log } = await start();
  await until(() => log.some((line) => line.includes("@desk")));
  door.rename("robin");
  await vi.waitFor(async () => {
    expect(
      JSON.parse(await readFile(join(home, "status.json"), "utf8")),
    ).toMatchObject({
      connected: true,
      agent: "robin",
    });
  });
  door.say("Still here?");
  await until(() => door.answers.length === 1);
  expect(door.streams).toBe(1);
});
