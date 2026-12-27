import { lstat, realpath } from "node:fs/promises";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { chmod, mkdir } from "./home-fs.ts";
import { claudeHome } from "./hook-events.ts";
import {
  AgentFailed,
  agentFolder,
  checkAgentFolder,
  within,
} from "./line-agents.ts";
import { openLineFiles } from "./line-files.ts";
import type { GroupProgram } from "./line-group-claude.ts";
import { sessionId } from "./line-history.ts";
import {
  childOwner,
  type LineStore,
  newSession,
  ownerAlive,
} from "./line-state.ts";

import { answerLimit, type Step } from "./line-steps.ts";

type Options = {
  changed?: () => void;
  step?: (run: string, value: Step) => void;
  folder: string;
  home: string;
  projects?: string;
  store: LineStore;
  minutes: number;
  signal: AbortSignal;
  log: (line: string) => void;
  fail: (error: Error) => void;
};

export type GroupResult =
  | { text: string; restarted: boolean; stopped?: true }
  | { failure: "timeout" | "program" };

type Job = {
  run: string;
  link: string;
  thread: string | null;
  prompt: string;
  instruction: string;
  reply: (result: GroupResult) => Promise<void>;
};

type Active = {
  job: Job;
  cancel: AbortController;
  startedAt: string;
  reset?: true;
  answering?: boolean;
};

async function directory(path: string) {
  await mkdir(path, { mode: 0o700 }).catch((error: NodeJS.ErrnoException) => {
    if (error.code !== "EEXIST") throw error;
  });
  const info = await lstat(path, { bigint: true });
  if (!info.isDirectory() || (await realpath(path)) !== path)
    throw new Error("Unsafe group directory.");
  await chmod(path, 0o700);
  return `${info.ino}:${info.birthtimeNs}`;
}

export async function groupRunner(
  options: Options,
  make: (config: string) => GroupProgram,
) {
  const { folder, home, projects, store, signal, log, fail } = options;
  const { data } = store;
  const root = `${folder}-groups`;
  if (projects && (within(projects, root) || within(root, projects))) {
    log("groups off: the groups folder overlaps --projects");
    return;
  }
  let config: string;
  try {
    config = join(await realpath(home), "claude-groups");
    const personal = await realpath(claudeHome()).catch(() =>
      resolve(claudeHome()),
    );
    if (within(config, personal) || within(personal, config))
      throw new Error("Shared configuration.");
    if ((await realpath(root).catch(() => root)) !== root)
      throw new Error("Unsafe group directory.");
    if ((await agentFolder(root, home, "group-folders.json")) !== root)
      throw new Error("Unsafe group directory.");
    await directory(root);
    await directory(config);
  } catch {
    log("groups off: the groups folder or configuration is unavailable");
    return;
  }
  const program = make(config);
  const save = (edit: () => void) =>
    store.change(edit).catch((error) => {
      fail(error);
      throw error;
    });

  async function turn(current: Active, key: string): Promise<GroupResult> {
    const { job, cancel } = current;
    let said = "";
    const limit = AbortSignal.timeout(options.minutes * 60_000);
    const stop = AbortSignal.any([signal, limit, cancel.signal]);
    try {
      let session = data.groups[key] ?? newSession();
      const fresh = session.reset;
      while (ownerAlive(data.children[session.id]))
        await sleep(200, undefined, { signal: stop });
      stop.throwIfAborted();
      if (fresh) session = newSession();
      await directory(config);
      await directory(root);
      const link = join(root, job.link);
      const topic = join(link, job.thread ?? "main");
      await directory(link);
      const stamp = await directory(topic);
      await checkAgentFolder(topic, home);
      const files = await openLineFiles(topic, home);
      const launch = () =>
        files.runHere(stamp, (cwd) =>
          program({
            cwd,
            prompt: job.prompt,
            instruction: job.instruction,
            signal: stop,
            session: { id: session.id, started: session.started },
            onSaid(text) {
              if (!stop.aborted && said.length < answerLimit)
                said = (said ? `${said}\n\n${text}` : text).slice(
                  0,
                  answerLimit,
                );
            },
            onStep(step) {
              if (!stop.aborted) options.step?.(job.run, step);
            },
            beforeInput: (pid) =>
              save(() => {
                if (current.reset) session.reset = true;
                data.groups[key] = session;
                data.children[session.id] = childOwner(pid);
              }),
            onSession: () =>
              save(() => {
                session.started = true;
                if (current.reset) session.reset = true;
                data.groups[key] = session;
              }),
          }),
        );
      let restarted = false;
      try {
        const text = await launch().catch(async (error) => {
          stop.throwIfAborted();
          if (
            !(error instanceof AgentFailed) ||
            error.sentence !== "listener.codexLost"
          )
            throw error;
          restarted = session.started;
          delete data.children[session.id];
          session = newSession();
          return launch();
        });
        stop.throwIfAborted();
        return { text, restarted };
      } finally {
        if (!ownerAlive(data.children[session.id]))
          await save(() => {
            delete data.children[session.id];
          });
      }
    } catch (error) {
      if (cancel.signal.aborted)
        return { text: said, stopped: true, restarted: false };
      if (!signal.aborted)
        log(
          limit.aborted
            ? "group turn timed out"
            : `group turn failed${error instanceof AgentFailed ? `: ${error.sentence}${error.logDetail}` : ""}`,
        );
      return { failure: limit.aborted ? "timeout" : "program" };
    }
  }

  // Only the server queues work durably. A private listener, even an old
  // one, must never find a group message or answer in its queues.
  const waiting: Job[] = [];
  const active = new Map<string, Active>();
  const tasks = new Set<Promise<void>>();
  const seen = new Set<string>();
  const finished: string[] = [];
  const topic = (job: Pick<Job, "link" | "thread">) =>
    `${job.link}:${job.thread ?? "main"}`;
  function track(job: Job, task: Promise<void>) {
    const done = task.catch(fail).finally(() => {
      tasks.delete(done);
      finished.push(job.run);
      if (finished.length > 500) {
        seen.delete(finished[0]);
        finished.shift();
      }
      start();
    });
    tasks.add(done);
  }
  function start() {
    while (!signal.aborted && active.size < 2) {
      const index = waiting.findIndex((job) => !active.has(topic(job)));
      if (index < 0) return;
      const [job] = waiting.splice(index, 1);
      const key = topic(job);
      const current: Active = {
        job,
        cancel: new AbortController(),
        startedAt: new Date().toISOString(),
      };
      active.set(key, current);
      options.changed?.();
      track(
        job,
        turn(current, key)
          .then((result) => {
            current.answering = true;
            options.changed?.();
            if (!signal.aborted) return job.reply(result);
          })
          .finally(() => {
            active.delete(key);
          }),
      );
    }
  }
  return {
    enqueue(job: Job) {
      if (signal.aborted || seen.has(job.run)) return;
      if (
        !sessionId.test(job.link) ||
        (job.thread !== null && !/^[1-9]\d{0,18}$/.test(job.thread))
      )
        return;
      seen.add(job.run);
      waiting.push(job);
      start();
    },
    runs() {
      return [...active.values()]
        .filter((entry) => !entry.answering)
        .map(({ job, startedAt }) => ({ id: job.run, startedAt }));
    },
    stop(run: string) {
      for (const current of active.values()) {
        if (current.job.run === run && !current.answering)
          current.cancel.abort();
      }
      const index = waiting.findIndex((job) => job.run === run);
      if (index < 0) return;
      const [job] = waiting.splice(index, 1);
      track(job, job.reply({ text: "", stopped: true, restarted: false }));
    },
    fresh(link: string, thread: string | null) {
      const key = topic({ link, thread });
      const current = active.get(key);
      if (current) current.reset = true;
      // Retain the child's identity across a restart until it has exited.
      return save(() => {
        const session = data.groups[key];
        if (!session) return;
        if (current || ownerAlive(data.children[session.id]))
          session.reset = true;
        else delete data.groups[key];
      });
    },
    disconnect() {
      // The next stream replays only work that still has a live link.
      for (const job of waiting) seen.delete(job.run);
      waiting.length = 0;
    },
    async settled() {
      while (tasks.size) await Promise.all(tasks);
    },
  };
}
