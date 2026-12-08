import { spawn } from "node:child_process";
import { readFile, rm } from "node:fs/promises";
import { join } from "node:path";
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
  allowBroaderPermissions?: boolean;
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

const terminalT3 = new Set([
  "completed",
  "failed",
  "error",
  "interrupted",
  "cancelled",
  "rolled_back",
]);

type T3Ref = { id: string; runId?: string };

const waiterFile = (folder: string) => join(folder, "t3-waiter.json");
const touchWaiter = (folder: string) =>
  saveJson(waiterFile(folder), { at: Date.now() });

export async function resumeT3(
  folder: string,
  signal: AbortSignal,
): Promise<RunResult | null> {
  const job: Job | null = await readJson(join(folder, "job.json"));
  if (!job) return null;
  const env = childEnvironment();
  const external = join(folder, "external.json");
  let ref: T3Ref | null = await readJson(external);
  const call = (args: string[], input?: string) =>
    command(
      "t3",
      args,
      job.repo,
      AbortSignal.any([signal, AbortSignal.timeout(6000)]),
      input,
      env,
    );

  if (!ref?.runId) {
    const threads = await call([
      "thread",
      "list",
      "--project",
      job.repo,
      "--json",
    ])
      .then(({ code, stdout }) => (code === 0 ? JSON.parse(stdout) : null))
      .catch(() => null);
    if (Array.isArray(threads)) {
      const match = threads.find(
        (thread: { title: string; threadId: string }) =>
          ref ? thread.threadId === ref.id : thread.title === t3Title(job),
      );
      if (match) {
        ref = { id: match.threadId, runId: match.latestRunId ?? undefined };
        await saveJson(external, ref);
      }
    }
  }

  // Let the original CLI waiter publish its result while it is still alive.
  if (
    !ref ||
    Date.now() - ((await readJson(waiterFile(folder)))?.at ?? 0) < 10_000
  )
    return null;

  const show = await call([
    "thread",
    "show",
    "--messages",
    "0",
    "--json",
    ref.id,
  ]);
  if (show.code !== 0) return null;
  const { thread } = JSON.parse(show.stdout);
  if (!ref.runId && thread.latestRunId) {
    ref = { ...ref, runId: thread.latestRunId };
    await saveJson(external, ref);
  }

  if (ref.runId && env.T3_ACP_MCP_ENDPOINT && env.T3_ACP_MCP_AUTHORIZATION) {
    const result = await call(
      ["acp-mcp-call", "t3_thread_wait", "-"],
      JSON.stringify({
        threadId: ref.id,
        runId: ref.runId,
        untilOutput: true,
        timeoutMs: 2000,
      }),
    )
      .then(({ code, stdout }) =>
        code === 0 ? JSON.parse(stdout)?.structuredContent : null,
      )
      .catch(() => null);
    if (
      result?.status === "completed" &&
      result.output &&
      typeof result.output === "object"
    ) {
      const { base } = (await readJson(join(folder, "t3-base.json"))) ?? {};
      if (typeof base === "string")
        return verifyCommit(
          readResult(result.output, job.branch),
          job,
          base,
          signal,
        );
      return blocked(
        `T3-Thread ${ref.id} ist beendet. Der Ausgangscommit des Laufs fehlt.`,
      );
    }
  }

  if (
    !thread.pendingRequestCount &&
    (terminalT3.has(thread.status) || thread.status === "idle")
  )
    return blocked(
      `T3-Thread ${ref.id} ist beendet. Das strukturierte Ergebnis konnte nicht abgerufen werden.`,
    );
  return null;
}

const t3Title = (job: Job) => `${job.branch} · Zack dispatch`;

async function runT3(
  job: Job,
  folder: string,
  schema: string,
  base: string,
  signal: AbortSignal,
): Promise<RunResult | null> {
  await saveJson(join(folder, "t3-base.json"), { base });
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
      t3Title(job),
      "--output-schema",
      schema,
      "--wait",
      "--json",
      job.repo,
      "-",
    ],
    job.repo,
    signal,
    job.prompt,
    env,
  );
  const output = launch.stdout.trim();
  let response:
    | { threadId?: string; runId?: string; status?: string; output?: unknown }
    | undefined;
  try {
    response = JSON.parse(output);
  } catch {
    /* The waiter may have lost its connection. */
  }
  const threadId = response?.threadId;
  if (threadId)
    await saveJson(join(folder, "external.json"), {
      id: threadId,
      runId:
        response?.runId ??
        (await readJson(join(folder, "external.json")))?.runId,
    });
  if (response?.status === "completed")
    return readResult(response.output, job.branch);
  if (response?.status && terminalT3.has(response.status))
    return blocked(`The T3 run ended with status ${response.status}.`);
  if (
    launch.code !== 0 &&
    !threadId &&
    /ServerOwnsDatabaseError|No running T3 Code server|No T3 Code project matches/i.test(
      launch.stderr + output,
    )
  ) {
    return blocked(
      "T3 could not start a thread. Check the registered project and that the CLI matches the running server.",
    );
  }

  // The waiter can exit while the turn is paused or connectivity is lost.
  // The runner will keep observing the same run without issuing a new turn.
  return null;
}

async function execute(job: Job, folder: string, signal: AbortSignal) {
  const schema = join(folder, "schema.json");
  await saveJson(schema, resultSchema);
  const base = await git(job.repo, signal, ["rev-parse", "HEAD"]);
  if (job.executor === "t3") {
    const result = await runT3(job, folder, schema, base, signal);
    return result && verifyCommit(result, job, base, signal);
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
        job.allowBroaderPermissions ? "acceptEdits" : "dontAsk",
        ...(job.allowBroaderPermissions
          ? []
          : [
              "--safe-mode",
              "--strict-mcp-config",
              "--tools",
              "Read,Glob,Grep,Edit,Write,Bash",
            ]),
        "--permission-prompts",
        "none",
        "--session-id",
        job.id,
        "--max-budget-usd",
        "5",
        "--allowedTools",
        ...(!job.allowBroaderPermissions
          ? ["Read", "Glob", "Grep", "Edit", "Write"]
          : []),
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
      job.executor !== "t3" &&
      Date.now() >=
        Math.min(
          Date.parse(control?.leaseUntil ?? job.leaseUntil),
          Date.parse(job.deadline) - 12_000,
        )
    )
      controller.abort(new Error("The run lease or time limit ended."));
  };
  if (job.executor === "t3") await touchWaiter(folder);
  const timer =
    job.executor === "t3"
      ? setInterval(() => {
          void touchWaiter(folder).catch(() => undefined);
        }, 2000)
      : setInterval(() => {
          void check().catch(() =>
            controller.abort(new Error("Cannot read the run lease.")),
          );
        }, 1000);
  try {
    await check();
    let result: RunResult | null;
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
    if (result) await saveJson(join(folder, "result.json"), result);
  } finally {
    clearInterval(timer);
    if (job.executor === "t3") await rm(waiterFile(folder), { force: true });
  }
}

export async function launchWorker(job: Job, folder: string) {
  await saveJson(join(folder, "job.json"), job);
  if (job.executor === "t3") await touchWaiter(folder);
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
