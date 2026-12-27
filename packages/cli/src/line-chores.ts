import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { type Credentials, fetchApi } from "./client.ts";
import { mkdtemp, rm } from "./home-fs.ts";
import {
  claudeEnv,
  jsonLines,
  limitReached,
  runProgram,
  signedOut,
} from "./line-agents.ts";

const models = { fast: "haiku", balanced: "sonnet", deep: "opus" };
type Chore = {
  id: string;
  tier: keyof typeof models;
  system: string;
  prompt: string;
  schema: object;
  leaseSeconds: number;
  /** Set by the server. An older one has no such limit and gets one at a time. */
  atOnce?: number;
};
type Result =
  | { text: string }
  | { reason: "program" | "signed_out" | "timeout" }
  | { reason: "limit"; until?: string };

export type ChoreProgram = {
  name: string;
  run: (job: Chore, cwd: string, signal: AbortSignal) => Promise<Result>;
};

export function claudeChores(program: string): ChoreProgram {
  return {
    name: "claude",
    async run(job, cwd, signal) {
      const args = [
        "-p",
        "--model",
        models[job.tier],
        "--max-turns",
        "2",
        "--no-session-persistence",
        "--output-format",
        "stream-json",
        "--verbose",
        "--json-schema",
        JSON.stringify(job.schema),
        "--restricted",
        "--setting-sources",
        "",
        "--settings",
        JSON.stringify({ disableAllHooks: true }),
        "--disable-slash-commands",
        "--no-chrome",
        "--strict-mcp-config",
        "--tools",
        "",
        "--disallowedTools",
        "mcp__*",
        "--permission-mode",
        "dontAsk",
        "--permission-prompts",
        "none",
        "--system-prompt",
        "Follow the supplied instructions and return only the requested JSON.",
      ];
      let began = false;
      let unsafe = false;
      let text: string | undefined;
      let error = "";
      let until: string | undefined;
      const ended = await runProgram(
        program,
        args,
        {
          cwd,
          env: { ...claudeEnv(), CLAUDE_CODE_SAFE_MODE: "1" },
          killImmediately: true,
          input: `${job.system}\n\n${job.prompt}`,
          signal,
        },
        (child, stop) =>
          jsonLines(child, { signal }, (row) => {
            if (row.type === "system" && row.subtype === "init") {
              // Claude Code delivers --json-schema answers through StructuredOutput.
              const {
                tools,
                mcp_servers = [],
                plugins = [],
                skills = [],
              } = row;
              if (
                !Array.isArray(tools) ||
                tools.length > 1 ||
                (tools.length === 1 && tools[0] !== "StructuredOutput") ||
                !Array.isArray(mcp_servers) ||
                mcp_servers.length ||
                !Array.isArray(plugins) ||
                !plugins.every(
                  (plugin) =>
                    typeof plugin?.source === "string" &&
                    plugin.source.endsWith("@builtin"),
                ) ||
                !Array.isArray(skills) ||
                skills.length ||
                row.permissionMode !== "dontAsk"
              ) {
                unsafe = true;
                stop();
                return true;
              }
              began = true;
            } else if (
              row.type === "rate_limit_event" &&
              row.rate_limit_info?.status === "rejected"
            ) {
              error = "rate_limit";
              const reset = row.rate_limit_info.resetsAt;
              if (
                typeof reset === "number" &&
                Number.isFinite(new Date(reset * 1000).getTime())
              )
                until = new Date(reset * 1000).toISOString();
            } else if (row.type === "assistant" && row.error) {
              error += ` ${row.error}`;
            } else if (row.type === "result") {
              if (row.is_error)
                error += ` ${row.result || row.errors || row.subtype}`;
              else if (began && row.is_error === false) {
                const answer = row.structured_output ?? row.result;
                text =
                  typeof answer === "string" ? answer : JSON.stringify(answer);
              }
            }
          }),
      );
      if (unsafe) return { reason: "program" };
      if (ended.code === 0 && typeof text === "string" && text.trim())
        return { text };
      const detail = `${error}\n${ended.stderr}`;
      if (limitReached.test(detail)) {
        const iso = detail.match(
          /\d{4}-\d\d-\d\dT[\d:.]+(?:Z|[+-]\d\d:\d\d)/,
        )?.[0];
        if (!until && iso && Number.isFinite(Date.parse(iso)))
          until = new Date(iso).toISOString();
        return { reason: "limit", until };
      }
      if (signedOut.test(detail)) return { reason: "signed_out" };
      return { reason: "program" };
    },
  };
}

export async function runChores(
  program: ChoreProgram,
  credentials: () => Promise<Credentials | null>,
  waiting: () => boolean,
  signal: AbortSignal,
) {
  const pause = (ms: number, stop = signal) =>
    sleep(ms, undefined, { signal: stop }).catch(() => undefined);
  async function post(
    path: string,
    body: unknown,
    {
      stop = signal,
      round,
      saved,
    }: { stop?: AbortSignal; round?: number; saved?: Credentials } = {},
  ) {
    const auth = saved ?? (await credentials());
    if (!auth) throw new Error("No sign-in");
    return fetchApi(
      auth.url,
      `/api/v1/chores/${path}`,
      {
        method: "POST",
        headers: {
          "content-type": "application/json",
          "x-zack-via": "cli",
          ...(round && { "x-zack-chore-round": String(round) }),
        },
        body: JSON.stringify(body),
        signal: stop,
      },
      auth,
      35_000,
    );
  }

  async function sendAnswer(
    path: string,
    result: Result,
    stop: AbortSignal,
    round?: number,
  ) {
    for (let delay = 500; ; delay = Math.min(3000, delay + 1000)) {
      stop.throwIfAborted();
      try {
        const reply = await post(path, result, { stop, round });
        if (reply.ok) return await reply.json();
        if (reply.status < 500) return null;
      } catch {
        // A restart can interrupt either the request or its response.
      }
      await pause(delay, stop);
    }
  }

  async function work(job: Chore) {
    const path = encodeURIComponent(job.id);
    const lease = job.leaseSeconds * 1000;
    // Leave time to send the answer. A correction shares the original lease.
    const delivery = AbortSignal.any([signal, AbortSignal.timeout(lease)]);
    const deadline = AbortSignal.timeout(
      Math.floor(lease - Math.min(5000, lease / 4)),
    );
    const stop = AbortSignal.any([signal, deadline]);
    for (let attempt = 0; attempt < 2; attempt++) {
      while (waiting() && !stop.aborted) await pause(100, stop);
      let result: Result;
      try {
        stop.throwIfAborted();
        const cwd = await mkdtemp(join(tmpdir(), "zack-chore-"));
        try {
          result = await program.run(job, cwd, stop);
        } finally {
          await rm(cwd, { recursive: true, force: true });
        }
      } catch {
        result = { reason: "program" };
      }
      if (signal.aborted) return;
      if (deadline.aborted) result = { reason: "timeout" };
      if ("reason" in result) {
        await sendAnswer(`${path}/failed`, result, delivery);
        return;
      }
      const answer = await sendAnswer(
        `${path}/answer`,
        result,
        delivery,
        attempt + 1,
      );
      if (answer?.state !== "again") return;
      // The data rule trusts instructions above it only.
      job.system = `${answer.note}\n\n${job.system}`;
    }
    await post(`${path}/failed`, { reason: "program" });
  }

  const running = new Set<Promise<void>>();
  let atOnce = 1;
  async function run(job: Chore, saved: Credentials) {
    try {
      await work(job);
    } catch {
      // No server or child output in the log. An unreported lease expires.
      await pause(10_000);
    } finally {
      // The keyring reader stops with the listener. Use this poll's login
      // and a fresh signal for a bounded, best-effort return of its lease.
      if (signal.aborted)
        await post(
          `${encodeURIComponent(job.id)}/failed`,
          { reason: "stopped" },
          { stop: AbortSignal.timeout(3000), saved },
        ).catch(() => undefined);
    }
  }

  while (!signal.aborted) {
    try {
      if (running.size >= atOnce) {
        await Promise.race(running);
        continue;
      }
      if (waiting()) {
        await pause(100);
        continue;
      }
      const auth = await credentials();
      if (!auth) throw new Error("No sign-in");
      const next = await post(
        "next",
        { programs: [program.name], wait: 25 },
        { saved: auth },
      );
      if (next.status === 204) continue;
      if (next.status === 404) {
        await pause(3_600_000);
        continue;
      }
      if (!next.ok) throw new Error("Chores unavailable");
      const job = await next.json();
      if (job.idle) await pause(job.again * 1000);
      else {
        atOnce = job.atOnce ?? 1;
        const task = run(job, auth).finally(() => running.delete(task));
        running.add(task);
      }
    } catch {
      // No server or child output in the log. An unreported lease expires.
      await pause(10_000);
    }
  }
  await Promise.all(running);
}
