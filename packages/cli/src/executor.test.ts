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

const start = async (executor: Job["executor"]) => {
  await saveJson(join(folder, "job.json"), {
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
