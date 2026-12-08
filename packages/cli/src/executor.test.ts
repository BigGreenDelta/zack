import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import {
  access,
  mkdir,
  mkdtemp,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { saveJson } from "./client.ts";
import { type Job, worker } from "./executor.ts";
import { dispatch } from "./work.ts";

let folder: string;
let repo: string;
let bin: string;

beforeEach(async () => {
  folder = await mkdtemp(join(tmpdir(), "zack-executor-"));
  repo = join(folder, "repo");
  bin = join(folder, "bin");
  await mkdir(bin);
  for (const args of [
    ["init", "-q", "-b", "main", repo],
    ["-C", repo, "config", "user.name", "Executor fixture"],
    ["-C", repo, "config", "user.email", "fixture@example.test"],
    ["-C", repo, "commit", "--allow-empty", "-qm", "Initial commit"],
  ])
    execFileSync("git", args);
  vi.stubEnv("PATH", bin + delimiter + process.env.PATH);
  vi.stubEnv("ZACK_TOKEN", "test-token");
});

afterEach(async () => {
  vi.unstubAllEnvs();
  await rm(folder, { recursive: true, force: true });
});

const start = async (executor: Job["executor"], state = folder) => {
  await saveJson(join(state, "job.json"), {
    id: randomUUID(),
    task: 1,
    repo,
    executor,
    prompt: "Edit the repo",
    branch: "zack/proof",
    leaseUntil: new Date(Date.now() + 120_000).toISOString(),
    deadline: new Date(Date.now() + 180_000).toISOString(),
  } satisfies Job);
};

it.skipIf(process.platform === "win32")(
  "waits for the T3 turn after cancellation and reads structured output separately from its reply",
  async () => {
    await start("t3");
    await writeFile(
      join(bin, "t3"),
      `#!/usr/bin/env node
const fs = require("node:fs");
const { execFileSync } = require("node:child_process");
const args = process.argv.slice(2);
if (!args.includes("--wait") || !args.includes("--json")) {
  console.error("No running T3 Code server");
  process.exit(1);
}
fs.writeFileSync("../started", "");
const timer = setInterval(() => {
  if (!fs.existsSync("../finish")) return;
  clearInterval(timer);
  execFileSync("git", ["commit", "--allow-empty", "-qm", "Agent commit"]);
  execFileSync("git", ["branch", args[args.indexOf("--branch") + 1]]);
  console.log(JSON.stringify({threadId: "test-thread", runId: "test-run", status: "completed",
    reply: "A plain-text reply",
    output: {outcome: "done", bullets: ["Structured result"], evidence: "Agent commit", branch: "zack/proof", pr: null}}));
}, 30);
`,
      { mode: 0o755 },
    );
    const running = worker(folder);
    try {
      await vi.waitFor(() => access(join(folder, "started")));
      await saveJson(join(folder, "control.json"), { cancelled: true });
      await sleep(1100);
      await expect(access(join(folder, "result.json"))).rejects.toMatchObject({
        code: "ENOENT",
      });
    } finally {
      await writeFile(join(folder, "finish"), "");
      await running;
    }
    expect(
      JSON.parse(await readFile(join(folder, "result.json"), "utf8")),
    ).toMatchObject({
      outcome: "done",
      bullets: ["Structured result"],
      evidence: "Agent commit",
    });
  },
);

it.skipIf(process.platform === "win32")(
  "launches Claude with an allowlist and no Zack token by default",
  async () => {
    await writeFile(
      join(bin, "claude"),
      `#!/usr/bin/env node
const fs = require("node:fs");
fs.writeFileSync("../claude-arguments", JSON.stringify({ args: process.argv.slice(2), hasToken: !!process.env.ZACK_TOKEN }));
console.log(JSON.stringify({structured_output: {outcome: "blocked", bullets: [], evidence: "Fixture", branch: "", pr: null}}));
`,
      { mode: 0o755 },
    );
    await start("claude");
    await worker(folder);
    const argumentsPath = join(folder, "claude-arguments");
    const readArgs = async () =>
      JSON.parse(await readFile(argumentsPath, "utf8"));
    expect(await readArgs()).toMatchObject({
      hasToken: false,
      args: expect.arrayContaining([
        "dontAsk",
        "--safe-mode",
        "--tools",
        "--allowedTools",
        "Read",
        "Write",
      ]),
    });
  },
);

async function reconcileExistingRun() {
  const finish = vi.fn((result: object) => result);
  const api = (async (name: string, input: object) => {
    switch (name) {
      case "me":
        return { kind: "agent" };
      case "run.list":
        return [
          {
            id: "run-state",
            runner: "laptop",
            task: 1,
            executor: "t3",
            leaseUntil: new Date(Date.now() + 120_000).toISOString(),
          },
        ];
      case "run.heartbeat":
        return { leaseUntil: new Date(Date.now() + 120_000).toISOString() };
      case "run.finish":
        return finish(input);
      default:
        throw new Error(name);
    }
  }) as Parameters<typeof dispatch>[0];
  await dispatch(
    api,
    {
      executor: "t3",
      concurrency: 1,
      minutes: 45,
      once: true,
      dryRun: false,
    },
    {},
    { root: folder, runner: "laptop", url: "http://localhost" },
    AbortSignal.timeout(2500),
    async () => {},
  );
  return finish;
}

it.skipIf(process.platform === "win32")(
  "reconciles an exited T3 waiter after restart without launching another turn",
  async () => {
    vi.stubEnv("T3_ACP_MCP_ENDPOINT", undefined);
    vi.stubEnv("T3_ACP_MCP_AUTHORIZATION", undefined);
    const state = join(folder, "run-state");
    await start("t3", state);
    await writeFile(
      join(bin, "t3"),
      `#!/usr/bin/env node
const [group, action] = process.argv.slice(2);
const thread = process.argv.at(-1);
if (group === "thread" && action === "list") {
  console.log(JSON.stringify([{title: "zack/proof · Zack dispatch", threadId: "t3-thread", latestRunId: "t3-run"}]));
} else if (group === "thread" && action === "show" && thread === "t3-thread") {
  console.log(JSON.stringify({thread: {status: "completed", pendingRequestCount: 0}}));
} else {
  require("node:fs").writeFileSync("../unexpected-launch", "");
  process.exitCode = 1;
}
`,
      { mode: 0o755 },
    );
    const finish = await reconcileExistingRun();
    expect(finish).toHaveBeenCalledWith(
      expect.objectContaining({
        outcome: "blocked",
        externalRef: "t3-thread",
        evidence: expect.stringMatching(/T3-Thread t3-thread ist beendet/),
      }),
    );
    expect(
      JSON.parse(await readFile(join(state, "external.json"), "utf8")),
    ).toMatchObject({ id: "t3-thread", runId: "t3-run" });
    await expect(
      access(join(folder, "unexpected-launch")),
    ).rejects.toMatchObject({ code: "ENOENT" });
  },
);

it.skipIf(process.platform === "win32")(
  "recovers structured T3 output for the original run after an input pause",
  async () => {
    vi.stubEnv("T3_ACP_MCP_ENDPOINT", "http://localhost:1/mcp");
    vi.stubEnv("T3_ACP_MCP_AUTHORIZATION", "fixture-authorization");
    const state = join(folder, "run-state");
    await start("t3", state);
    await writeFile(
      join(bin, "t3"),
      `#!/usr/bin/env node
const {execFileSync} = require("node:child_process");
const [group, action] = process.argv.slice(2);
if (group === "thread" && action === "start") {
  execFileSync("git", ["commit", "--allow-empty", "-qm", "Agent commit"]);
  execFileSync("git", ["branch", "zack/proof"]);
  console.log(JSON.stringify({threadId: "t3-thread", runId: "t3-run", status: "waiting"}));
  process.exitCode = 2;
} else if (group === "thread" && action === "show") {
  console.log(JSON.stringify({thread: {status: "completed", pendingRequestCount: 0}}));
} else if (group === "thread" && action === "list") {
  console.log("[]");
} else if (group === "acp-mcp-call" && action === "t3_thread_wait") {
  const input = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
  if (input.threadId !== "t3-thread" || input.runId !== "t3-run" || !input.untilOutput) process.exit(1);
  console.log(JSON.stringify({structuredContent: {status: "completed", timedOut: false,
    output: {outcome: "done", evidence: "Use the selected answer", bullets: [], branch: "zack/proof", pr: null}}}));
} else process.exitCode = 1;
`,
      { mode: 0o755 },
    );
    await worker(state);
    const finish = await reconcileExistingRun();
    expect(finish).toHaveBeenCalledWith(
      expect.objectContaining({
        outcome: "done",
        evidence: "Use the selected answer",
        externalRef: "t3-thread",
      }),
    );
  },
);
