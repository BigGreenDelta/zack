import { spawn } from "node:child_process";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { readJson, saveJson } from "./client.ts";

export type ExecutorName = "t3" | "claude" | "codex";
export type RunResult = {
  outcome: "done" | "blocked" | "needs_input" | "cancelled";
  bullets: string[];
  evidence: string;
  branch?: string;
  url?: string;
};

const resultSchema = {
  type: "object",
  additionalProperties: false,
  required: ["outcome", "bullets", "evidence", "branch", "pr"],
  properties: {
    outcome: { type: "string", enum: ["done", "blocked", "needs_input"] },
    bullets: { type: "array", items: { type: "string" }, maxItems: 5 },
    evidence: { type: "string" },
    branch: { type: "string" },
    pr: { type: ["string", "null"] },
  },
};

export type Job = {
  id: string;
  task: number;
  repo: string;
  executor: ExecutorName;
  prompt: string;
  branch: string;
  leaseUntil: string;
  deadline: string;
};

export const blocked = (evidence: string): RunResult => ({
  outcome: "blocked",
  bullets: [],
  evidence,
});

function command(
  executable: string,
  args: string[],
  cwd: string,
  signal: AbortSignal,
  input = "",
  env: NodeJS.ProcessEnv = process.env,
) {
  signal.throwIfAborted();
  return new Promise<{ code: number | null; stdout: string; stderr: string }>(
    (resolve, reject) => {
      const group = process.platform !== "win32";
      const child = spawn(executable, args, {
        cwd,
        env,
        detached: group,
        stdio: "pipe",
      });
      let stdout = "";
      let stderr = "";
      let killTimer: ReturnType<typeof setTimeout>;
      const terminate = (how: NodeJS.Signals) => {
        if (!child.pid) return;
        try {
          if (group) process.kill(-child.pid, how);
          else child.kill(how);
        } catch {
          // The process has already exited.
        }
      };
      const stop = () => {
        terminate("SIGTERM");
        killTimer = setTimeout(() => terminate("SIGKILL"), 3000);
      };
      signal.addEventListener("abort", stop, { once: true });
      child.stdin.on("error", () => {});
      child.stdin.end(input);
      child.stdout.setEncoding("utf8").on("data", (chunk: string) => {
        stdout = (stdout + chunk).slice(-1024 * 1024);
      });
      child.stderr.setEncoding("utf8").on("data", (chunk: string) => {
        stderr = (stderr + chunk).slice(-8192);
      });
      child.once("error", reject);
      child.once("close", async (code) => {
        signal.removeEventListener("abort", stop);
        if (signal.aborted) {
          // Terminate descendants even if the agent process exits before them.
          terminate("SIGKILL");
          clearTimeout(killTimer);
          reject(signal.reason);
          return;
        }
        resolve({ code, stdout, stderr });
      });
    },
  );
}

const line = (value: string, size: number) =>
  value.replace(/\s+/g, " ").trim().slice(0, size);
function readResult(raw: unknown, branch: string): RunResult {
  const segments =
    typeof raw === "string"
      ? JSON.parse(raw.trim().replace(/^```(?:json)?\s*|\s*```$/g, ""))
      : raw;
  if (
    !segments ||
    !["done", "blocked", "needs_input"].includes(segments.outcome) ||
    !Array.isArray(segments.bullets) ||
    typeof segments.evidence !== "string" ||
    !segments.evidence.trim()
  )
    return blocked(
      "The executor did not provide a valid result with evidence.",
    );
  const url = typeof segments.pr === "string" ? URL.parse(segments.pr) : null;
  return {
    outcome: segments.outcome,
    bullets: segments.bullets
      .filter((item: unknown) => typeof item === "string")
      .map((item: string) => line(item, 120))
      .filter(Boolean)
      .slice(0, 5),
    evidence: line(segments.evidence, 450),
    branch,
    ...(url &&
    ["https:", "http:"].includes(url.protocol) &&
    !url.username &&
    !url.password &&
    url.href.length <= 400
      ? { url: url.href }
      : {}),
  };
}

function childEnvironment() {
  const env = { ...process.env };
  // The runner owns Zack writes. Don't expose a token from the runner's environment.
  delete env.ZACK_TOKEN;
  delete env.CLAUDECODE;
  return env;
}

async function git(repo: string, signal: AbortSignal, args: string[]) {
  const child = await command("git", args, repo, signal);
  if (child.code !== 0)
    throw new Error(`Git could not ${args[0]} in the mapped repository.`);
  return child.stdout.trim();
}

export async function repoRoot(repo: string) {
  return git(repo, AbortSignal.timeout(10_000), [
    "rev-parse",
    "--show-toplevel",
  ]);
}

const t3Call = async (
  repo: string,
  signal: AbortSignal,
  tool: string,
  args: object,
) => {
  const result = await command(
    "t3",
    ["acp-mcp-call", tool, "-"],
    repo,
    signal,
    JSON.stringify(args),
  );
  if (result.code !== 0) throw new Error("T3 tool call failed.");
  const data = JSON.parse(result.stdout);
  if (data.isError || !data.structuredContent)
    throw new Error("T3 rejected the tool call.");
  return data.structuredContent;
};

async function runT3(
  job: Job,
  folder: string,
  schema: string,
  base: string,
  signal: AbortSignal,
): Promise<RunResult> {
  const env = childEnvironment();
  const launch = await command(
    "t3",
    [
      "thread",
      "start",
      "--worktree",
      base,
      "--branch",
      job.branch,
      "--title",
      `Z-${job.task} · Zack dispatch`,
      "--output-schema",
      schema,
      "--json",
      job.repo,
      "-",
    ],
    job.repo,
    signal,
    job.prompt,
    env,
  );
  if (launch.code !== 0) {
    return blocked(
      launch.stderr.includes("ServerOwnsDatabaseError")
        ? "T3 CLI and running server versions differ. Use the CLI matching the running server."
        : "T3 could not start a thread. Check that the mapped repository is registered as a project and that T3 is running.",
    );
  }
  const { threadId, runId } = JSON.parse(launch.stdout);
  if (typeof threadId !== "string" || typeof runId !== "string")
    return blocked("T3 did not return a thread and run ID.");
  await saveJson(join(folder, "external.json"), { id: threadId });
  const bridged = !!(env.T3_ACP_MCP_ENDPOINT && env.T3_ACP_MCP_AUTHORIZATION);
  try {
    while (!signal.aborted) {
      if (bridged) {
        const run = await t3Call(job.repo, signal, "t3_thread_wait", {
          threadId,
          runId,
          timeoutMs: 3000,
        });
        if (!run.timedOut) {
          if (run.status !== "completed")
            return blocked(`The T3 run ended with status ${run.status}.`);
          if (run.output) return readResult(run.output, job.branch);
        }
      }
      const show = await command(
        "t3",
        ["thread", "show", "--messages", "10", "--json", threadId],
        job.repo,
        signal,
        "",
        env,
      );
      if (show.code !== 0) throw new Error("Could not read the T3 thread.");
      const { thread, messages, error } = JSON.parse(show.stdout);
      if (thread.pendingRequestCount > 0)
        return {
          ...blocked(`T3 is waiting for an answer. Open thread ${threadId}.`),
          outcome: "needs_input",
        };
      if (
        [
          "idle",
          "completed",
          "failed",
          "error",
          "interrupted",
          "cancelled",
        ].includes(thread.status)
      ) {
        const reply = messages.findLast(
          (message: { role: string; runId: string }) =>
            message.role === "assistant" && message.runId === runId,
        );
        if (reply) return readResult(reply.text, job.branch);
        if (error || thread.status !== "idle")
          return blocked(
            "The T3 run did not return its result. Open thread " +
              threadId +
              ".",
          );
      }
      await sleep(4000, undefined, { signal });
    }
    signal.throwIfAborted();
  } catch {
    if (!signal.aborted)
      return blocked(
        `Could not read the result. Inspect T3 thread ${threadId}.`,
      );
    if (bridged) {
      try {
        await t3Call(
          job.repo,
          AbortSignal.timeout(8000),
          "t3_thread_interrupt",
          { threadId, runId, reason: "Zack runner stopped" },
        );
        throw signal.reason;
      } catch (stopError) {
        if (stopError === signal.reason) throw stopError;
      }
    }
    return blocked(
      "Stop T3 thread " +
        threadId +
        " in T3 Code. Zack could not interrupt it.",
    );
  }
  return blocked("No T3 result.");
}

async function execute(job: Job, folder: string, signal: AbortSignal) {
  const schema = join(folder, "schema.json");
  await saveJson(schema, resultSchema);
  const base = await git(job.repo, signal, ["rev-parse", "HEAD"]);
  if (job.executor === "t3") {
    const result = await runT3(job, folder, schema, base, signal);
    return verifyCommit(result, job, base, signal);
  }

  const cwd = join(folder, "checkout");
  await git(job.repo, signal, ["worktree", "add", "-b", job.branch, cwd, base]);
  const env = childEnvironment();
  const prompt =
    job.prompt +
    "\nYou are already in the disposable worktree on branch " +
    job.branch +
    ".";
  let result: RunResult;
  if (job.executor === "claude") {
    await saveJson(join(folder, "external.json"), { id: job.id });
    const response = await command(
      "claude",
      [
        "-p",
        "--output-format",
        "json",
        "--json-schema",
        JSON.stringify(resultSchema),
        "--permission-mode",
        "acceptEdits",
        "--permission-prompts",
        "none",
        "--session-id",
        job.id,
        "--max-budget-usd",
        "5",
        "--allowedTools",
        "Bash(git status *)",
        "Bash(git diff *)",
        "Bash(git add *)",
        "Bash(git commit *)",
        "Bash(git rev-parse *)",
      ],
      cwd,
      signal,
      prompt,
      env,
    );
    if (response.code !== 0)
      return blocked(
        "Claude exited before reporting a result. Check Claude Code authentication and permissions.",
      );
    const reply = JSON.parse(response.stdout);
    result = reply.is_error
      ? blocked(
          "Claude did not complete the run. Check the saved Claude session.",
        )
      : readResult(reply.structured_output ?? reply.result, job.branch);
  } else {
    const output = join(folder, "last.json");
    const common = await git(cwd, signal, [
      "rev-parse",
      "--path-format=absolute",
      "--git-common-dir",
    ]);
    const response = await command(
      "codex",
      [
        "exec",
        "-C",
        cwd,
        "--sandbox",
        "workspace-write",
        "--add-dir",
        common,
        "--json",
        "--output-schema",
        schema,
        "-o",
        output,
        "-",
      ],
      cwd,
      signal,
      prompt,
      env,
    );
    const started = response.stdout
      .split("\n")
      .find((line) => line.includes('"thread.started"'));
    if (started)
      await saveJson(join(folder, "external.json"), {
        id: JSON.parse(started).thread_id,
      });
    if (response.code !== 0)
      return blocked(
        "Codex exited before reporting a result. Check Codex authentication and sandbox permissions.",
      );
    result = readResult(await readFile(output, "utf8"), job.branch);
  }
  return verifyCommit(result, job, base, signal);
}

async function verifyCommit(
  result: RunResult,
  job: Job,
  base: string,
  signal: AbortSignal,
) {
  if (result.outcome !== "done") return result;
  const commit = await git(job.repo, signal, [
    "rev-parse",
    "--verify",
    job.branch,
  ]).catch(() => null);
  if (commit && commit !== base) return result;
  return {
    ...blocked(
      "No commit was found on the run branch. The worktree was kept for inspection.",
    ),
    branch: job.branch,
  };
}

export async function worker(folder: string) {
  const job: Job = await readJson(join(folder, "job.json"));
  if (!job) throw new Error("Run state is missing.");
  const controller = new AbortController();
  const check = async () => {
    const control = await readJson(join(folder, "control.json"));
    if (control?.cancelled) controller.abort(new Error("Run cancelled."));
    else if (
      Date.now() >=
      Math.min(
        Date.parse(control?.leaseUntil ?? job.leaseUntil),
        Date.parse(job.deadline) - 12_000,
      )
    )
      controller.abort(new Error("The run lease or time limit ended."));
  };
  const timer = setInterval(() => {
    void check().catch(() =>
      controller.abort(new Error("Cannot read the run lease.")),
    );
  }, 1000);
  try {
    await check();
    let result: RunResult;
    try {
      result = await execute(job, folder, controller.signal);
    } catch (error) {
      const missing = (error as NodeJS.ErrnoException).code === "ENOENT";
      result = blocked(
        controller.signal.aborted
          ? controller.signal.reason.message
          : missing
            ? "The executor or a required executable could not be found."
            : "The executor failed or returned invalid JSON. Inspect the worktree and agent session.",
      );
    }
    await saveJson(join(folder, "result.json"), result);
  } finally {
    clearInterval(timer);
  }
}

export async function launchWorker(job: Job, folder: string) {
  await saveJson(join(folder, "job.json"), job);
  const child = spawn(
    process.execPath,
    [process.argv[1], "__run-worker", folder],
    {
      detached: true,
      stdio: "ignore",
      env: childEnvironment(),
    },
  );
  await new Promise<void>((resolve, reject) => {
    child.once("spawn", resolve);
    child.once("error", reject);
  });
  child.unref();
}
