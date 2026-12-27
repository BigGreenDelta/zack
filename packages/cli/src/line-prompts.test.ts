import { mkdir, mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { type Door, startDoor } from "../test/line-door.ts";
import type { LineAgent, RunInput } from "./line-agents.ts";
import { lineTimings, runLine } from "./line-listener.ts";
import {
  type LineAttachment,
  type LineMessage,
  LineStore,
} from "./line-state.ts";
import { plainPrompt } from "./line-text.ts";

let door: Door;
let home: string;
let runs: RunInput[];
let reply: (input: RunInput) => Promise<string> | string;
let stops: (() => Promise<unknown>)[];

beforeEach(async () => {
  door = await startDoor();
  door.files = "on";
  door.events = door.sets = door.prompts = true;
  home = join(await mkdtemp(join(tmpdir(), "line-")), "state");
  await mkdir(join(home, "..", "work"));
  runs = [];
  stops = [];
  reply = () => "Done";
});
afterEach(async () => {
  for (const stop of stops) await stop();
  await door.stop();
});

async function start(agent: Partial<LineAgent> = {}) {
  const controller = new AbortController();
  const store = await LineStore.open(home);
  const ended = runLine({
    store,
    home,
    folder: join(home, "..", "work"),
    agent: {
      name: "Claude Code",
      ownSetup: true,
      followUps: true,
      run: async (input) => {
        runs.push(input);
        const answer = await reply(input);
        await input.onSession(input.session.id);
        return answer;
      },
      ...agent,
    },
    minutes: 15,
    credentials: async () => ({ url: door.url, token: door.token }),
    recheck: async () => false,
    signal: controller.signal,
    log: () => undefined,
    timings: {
      ...lineTimings,
      silent: 60_000,
      check: 20,
      retry: 10,
      gather: 50,
    },
  }).catch((error: Error) => error);
  const stop = () => {
    controller.abort();
    return ended;
  };
  stops.push(stop);
  return stop;
}
const until = (check: () => unknown) =>
  vi.waitFor(() => expect(check()).toBeTruthy(), {
    timeout: 15_000,
    interval: 5,
  });
const forever = ({ signal }: RunInput) =>
  new Promise<string>((_, reject) => {
    if (signal.aborted) return reject(signal.reason);
    signal.addEventListener("abort", () => reject(signal.reason));
  });
const typed = (text: string, extra: Partial<LineMessage> = {}) =>
  door.say(text, {
    from: "telegram",
    linkId: door.linkId ?? undefined,
    chat: "private",
    ownCommand: true,
    ...extra,
  });
function file(): LineAttachment {
  const id = crypto.randomUUID();
  const data = Buffer.from("private bytes");
  door.inputs.set(id, data);
  return {
    id,
    part: "1",
    caption: "/check:list",
    name: "a.txt",
    kind: "document",
    mime: "text/plain",
    forwarded: false,
    size: data.length,
  };
}

it("hands over a marked command only as the person's own new message", async () => {
  const cases: Partial<LineMessage>[] = [
    {},
    { ownCommand: undefined },
    { chat: undefined },
    { from: "zack", linkId: undefined },
    { replyTo: { id: crypto.randomUUID(), text: "Before" } },
    { thread: "3", excerpt: "Before" },
    { pick: true },
    {
      files: [file()],
      expiresAt: new Date(Date.now() + 60_000).toISOString(),
    },
  ];
  for (const more of cases) typed("/check:list now", more);
  await start();
  await until(() => door.answers.length === cases.length);
  const given = runs.filter((run) => run.ownCommand !== undefined);
  expect(given.map((run) => run.ownCommand)).toEqual(["/check:list now"]);
  expect(given[0].privateChat).toBe(true);
});

it.each([
  ["its own setup is off", { ownSetup: false }, true],
  ["the program is another one", { name: "Codex" }, true],
  ["the server did not opt in", {}, false],
] as const)("hands over no command when %s", async (_, agent, prompts) => {
  door.prompts = prompts;
  typed("/check:list");
  await start(agent);
  await until(() => door.answers.length === 1);
  expect(runs[0].ownCommand).toBeUndefined();
});

it("never adds a command to a running turn or to another piece", async () => {
  let release = () => {};
  const added: string[] = [];
  reply = async (input) => {
    if (runs.length > 1) return "Done";
    await input.onSession(input.session.id);
    const stop = new AbortController();
    void input.followUps?.((prompt) => {
      added.push(prompt);
      return true;
    }, stop.signal);
    await new Promise<void>((resolve) => {
      release = resolve;
    });
    stop.abort();
    return "Done";
  };
  typed("Question", { ownCommand: undefined });
  await start();
  await until(() => runs.length === 1);
  const long = `/check:list ${"word ".repeat(500)}`;
  typed(long);
  typed("/second:piece", { ownCommand: undefined });
  await until(() => door.taken().length === 3);
  await new Promise((resolve) => setTimeout(resolve, 200));
  expect(added).toEqual([]);
  release();
  await until(() => door.answers.length === 3);
  expect(runs[1].ownCommand).toBe(long);
  expect(runs[1].prompt).not.toContain("/second:piece");
  expect(runs[2].ownCommand).toBeUndefined();
});

it("does not run a command again after a crash", async () => {
  reply = forever;
  typed("/check:list");
  const stop = await start();
  await until(() => runs.length === 1);
  await stop();
  reply = () => "Done";
  await start();
  await until(() => door.answers.length === 1);
  expect(runs.map((run) => run.ownCommand)).toEqual(["/check:list", undefined]);
});

it("keeps what a quote made it say private, also after Stop", async () => {
  reply = (input) => {
    input.onSaid?.("Selected words");
    return forever(input);
  };
  const quote = { ownCommand: undefined, thread: "3", excerpt: "Selected" };
  const first = typed("Why?", quote);
  await start({ ownSetup: false });
  await until(() => runs.length === 1);
  await until(() => door.taken().length === 1);
  door.control("event", { kind: "stop", run: first });
  await until(() => door.answers.length);
  typed("And?", quote);
  await until(() => runs.length === 2);
  typed("/stop", { ownCommand: undefined, thread: "3" });
  await until(
    () => door.answers.filter((a) => a.replyTo !== first).length >= 2,
  );
  const open = door.answers.filter((a) =>
    JSON.stringify(a).includes("Selected words"),
  );
  expect(open).toHaveLength(2);
  for (const answer of open) {
    expect(answer).toHaveProperty("private", true);
  }
});

it("keeps the answer private when the quote came as an addition", async () => {
  let added = false;
  reply = async (input) => {
    await input.onSession(input.session.id);
    const stop = new AbortController();
    await new Promise<void>((resolve) => {
      void input.followUps?.((_, taken) => {
        taken();
        added = true;
        resolve();
        return true;
      }, stop.signal);
    });
    stop.abort();
    return "Selected words";
  };
  const plain = { ownCommand: undefined, thread: "3" };
  typed("Question", plain);
  await start({ ownSetup: false });
  await until(() => runs.length === 1);
  typed("Why?", { ...plain, excerpt: "Selected" });
  await until(() => door.answers.length);
  expect(added).toBe(true);
  expect(door.answers[0]).toHaveProperty("private", true);
});

it("leaves no file mention from others for the program to follow", () => {
  const content = "see @~/other.txt \n @notes.txt and me@example.org";
  const prompt = plainPrompt(
    {
      id: crypto.randomUUID(),
      text: "",
      at: "",
      replyTo: null,
    },
    {
      manifest: "out.json",
      images: [],
      inputs: [
        {
          path: "a.txt",
          name: "a.txt",
          mime: "text/plain",
          size: 1,
          caption: "Look at @mine.txt",
          forwarded: false,
          content,
        },
        {
          path: "b.txt",
          name: "@name.txt",
          mime: "text/plain",
          size: 1,
          caption: "Look at @forwarded.txt",
          forwarded: true,
        },
      ],
    },
  );
  expect(prompt).not.toMatch(/@(?:forwarded|name)/);
  expect(prompt).toContain("@mine.txt");
  const quoted = prompt.split("\n").find((line) => line.includes("other.txt"));
  expect(quoted).not.toContain("@");
  expect(JSON.parse(quoted ?? "")).toBe(content);
});
