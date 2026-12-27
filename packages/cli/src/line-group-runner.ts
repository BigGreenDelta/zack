import { lstat, realpath } from "node:fs/promises";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { type LineQuestion, questionText } from "@zack/core/line-question";
import { t } from "@zack/i18n";
import { chmod, mkdir } from "./home-fs.ts";
import { claudeHome } from "./hook-events.ts";
import {
  AgentFailed,
  agentFolder,
  checkAgentFolder,
  within,
} from "./line-agents.ts";
import { groupTopic, openLineFiles, removeGroup } from "./line-files.ts";
import type { GroupProgram } from "./line-group-claude.ts";
import type { FileResult, groupFiles } from "./line-group-files.ts";
import { sessionId } from "./line-history.ts";
import {
  jobTurns,
  type Notification,
  type PrivateSchedule,
} from "./line-jobs.ts";
import { askInstruction } from "./line-questions.ts";
import {
  childOwner,
  type GroupQuestions,
  type GroupSession,
  type LineStore,
  newSession,
  ownerAlive,
} from "./line-state.ts";
import { answerLimit, type Step } from "./line-steps.ts";
import { fileNotice, Refused } from "./line-transfer.ts";

type Options = {
  changed?: () => void;
  schedule?: PrivateSchedule;
  canSchedule?: () => boolean;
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
  | ({
      text: string;
      restarted: boolean;
      stopped?: true;
      question?: LineQuestion;
    } & FileResult)
  | { failure: "timeout" | "program" };

type Job = {
  run: string;
  link: string;
  thread: string | null;
  notification?: Notification;
  questions?: boolean;
  replyTo?: string;
  transfer?: ReturnType<typeof groupFiles>;
  prompt: string;
  instruction: string;
  reply: (result: GroupResult) => Promise<void> | Promise<undefined | "plain">;
};

type Active = {
  job: Job;
  cancel: AbortController;
  startedAt: string;
  reset?: true;
  answering?: boolean;
  stoppedQuestion?: string | null;
  removed?: boolean;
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
  const jobs = await jobTurns(
    root,
    home,
    store,
    program,
    signal,
    log,
    options.schedule,
  ).catch(() => {
    log("groups off: the groups folder is unavailable");
  });
  if (!jobs) return;
  const { run: runJob } = jobs;
  const save = (edit: () => void) =>
    store.change(edit).catch((error) => {
      fail(error);
      throw error;
    });

  async function turn(current: Active, key: string): Promise<GroupResult> {
    const { job, cancel } = current;
    let said = "";
    const limit = AbortSignal.timeout(
      Math.max(
        0,
        Math.min(
          options.minutes * 60_000,
          job.notification ? job.notification.expires - Date.now() : Infinity,
        ),
      ),
    );
    const stop = AbortSignal.any([signal, limit, cancel.signal]);
    try {
      if (job.notification) {
        await directory(config);
        await directory(root);
        const text = await runJob(job, job.notification.profile, stop);
        if (text === undefined) {
          cancel.abort();
          return { failure: "program" };
        }
        stop.throwIfAborted();
        return { text, restarted: false };
      }
      let session: GroupSession = data.groups[key] ?? newSession();
      const fresh = session.reset;
      while (ownerAlive(data.children[session.id]))
        await sleep(200, undefined, { signal: stop });
      stop.throwIfAborted();
      if (fresh) session = newSession();
      const open = session.questions;
      const prepare = async (next: GroupQuestions) => {
        if (!current.reset && !stop.aborted)
          await save(() => {
            session.questions = next;
            data.groups[key] = session;
          });
        return {
          ...(next.prepared ?? { text: "", restarted: false }),
          question: next.list[next.replies.length],
        };
      };
      if (open?.run === job.run && open.prepared) return prepare(open);
      let request = job.prompt;
      if (job.replyTo && open?.run === job.replyTo) {
        const replies = [...open.replies, job.prompt];
        if (job.questions && replies.length < open.list.length)
          return prepare({
            run: job.run,
            list: open.list,
            replies,
            prepared: { text: "", restarted: false },
          });
        request = replies
          .map(
            (answer, i) =>
              `> ${questionText(open.list[i]).replaceAll("\n", "\n> ")}\n${answer}`,
          )
          .join("\n\n");
      }
      await directory(config);
      await directory(root);
      const name = job.thread ?? "main";
      const { path, stamp, created, parent } = await groupTopic(
        root,
        job.link,
        name,
      );
      if (created || parent.created)
        await save(() => {
          let record = data.groupFolders[job.link];
          if (
            !record ||
            record.root !== parent.root ||
            record.parent !== parent.parent
          )
            record = data.groupFolders[job.link] = { ...parent, topics: {} };
          if (parent.created) record.created = true;
          if (created) record.topics[name] = stamp;
        });
      await checkAgentFolder(path, home);
      const files = await openLineFiles(path, home);
      stop.throwIfAborted();
      const transfer = job.transfer;
      // A killed listener leaves the folder of its turn in the topic.
      await files.cleanTurns();
      const folder =
        transfer || job.questions ? await files.start() : undefined;
      try {
        if (transfer && folder) {
          try {
            await transfer.receive(folder, stop);
          } catch (error) {
            stop.throwIfAborted();
            const reason = error instanceof Refused ? error.reason : "input";
            return {
              text: "",
              restarted: false,
              notice: t(data.language, fileNotice(reason)),
            };
          }
        }
        const prompt = [
          request,
          transfer && folder && transfer.prompt(folder),
          job.questions && folder && askInstruction(folder.questionPath),
        ]
          .filter(Boolean)
          .join("\n\n");
        const launch = () =>
          files.runHere(stamp, (cwd) =>
            program({
              cwd,
              prompt,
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
                if (!stop.aborted && !(transfer && step.said))
                  options.step?.(job.run, step);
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
          const result =
            transfer && folder
              ? await transfer.collect(folder, files, stop)
              : {};
          const prepared = { text, restarted, ...result };
          if (job.questions && folder && !current.reset) {
            const list = await folder.questions().catch(() => {
              log("ignored invalid group questions");
              return undefined;
            });
            stop.throwIfAborted();
            if (list)
              return prepare({ run: job.run, list, replies: [], prepared });
          }
          return prepared;
        } finally {
          if (!ownerAlive(data.children[session.id]))
            await save(() => {
              delete data.children[session.id];
            });
        }
      } finally {
        await folder
          ?.close()
          .catch(() => log("could not clear a group turn folder"));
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
  const cleaning = new Map<string, Promise<void>>();
  let linked: Set<string> | undefined;
  const seen = new Set<string>();
  const finished: string[] = [];
  const topic = (job: Pick<Job, "link" | "thread" | "notification">) =>
    job.notification ? "job" : `${job.link}:${job.thread ?? "main"}`;
  const live = (item: Job) =>
    item.notification?.private
      ? store.data.scope?.linkId === item.link
      : !linked || linked.has(item.link);
  const expired = (item: Job) =>
    item.notification && item.notification.expires <= Date.now();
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
  async function clean(link: string) {
    const keys = Object.keys(data.groups).filter((key) =>
      key.startsWith(`${link}:`),
    );
    // A listener killed while its child ran may have left that child alive.
    while (keys.some((key) => ownerAlive(data.children[data.groups[key].id]))) {
      if (signal.aborted || linked?.has(link)) return;
      await sleep(200, undefined, { signal }).catch(() => undefined);
    }
    if (signal.aborted || linked?.has(link)) return;
    const record = data.groupFolders[link];
    let failed = false;
    if (record) {
      try {
        await removeGroup(root, link, record);
      } catch {
        // Keep the record: the next list of links tries again.
        failed = true;
        log("could not remove a group folder");
      }
    }
    await save(() => {
      for (const key of keys) {
        delete data.children[data.groups[key].id];
        delete data.groups[key];
      }
      if (!failed) delete data.groupFolders[link];
    });
  }
  function cleanup(link: string) {
    if (
      cleaning.has(link) ||
      [...active.values()].some((row) => row.job.link === link)
    )
      return;
    const task = clean(link)
      .catch(fail)
      .finally(() => {
        cleaning.delete(link);
        start();
      });
    cleaning.set(link, task);
  }
  function start() {
    while (!signal.aborted) {
      // Private schedules use a private slot. Closed jobs leave a group slot free.
      const privateJob =
        active.get("job")?.job.notification?.profile === "private";
      const room = active.size < (privateJob ? 3 : 2);
      let index = room
        ? waiting.findIndex(
            (job) =>
              !job.notification &&
              !active.has(topic(job)) &&
              !cleaning.has(job.link),
          )
        : -1;
      if (index < 0 && !active.has("job"))
        index = waiting.findIndex(
          (item) =>
            item.notification &&
            (item.notification.profile === "private"
              ? options.canSchedule?.()
              : room),
        );
      if (index < 0) return;
      const [job] = waiting.splice(index, 1);
      if (expired(job) || !live(job)) {
        seen.delete(job.run);
        continue;
      }
      const key = topic(job);
      const current: Active = {
        job,
        cancel: new AbortController(),
        startedAt: new Date().toISOString(),
      };
      active.set(key, current);
      if (!job.notification) options.changed?.();
      track(
        job,
        turn(current, key)
          .then(async (result) => {
            current.answering = true;
            if (!job.notification) options.changed?.();
            if (
              signal.aborted ||
              current.removed ||
              expired(job) ||
              (job.notification && current.cancel.signal.aborted)
            )
              return;
            const receipt = await job.reply(result);
            if (job.notification) return;
            const session = data.groups[key];
            const open = session?.questions;
            if (signal.aborted || !open) return;
            if (
              open.run === job.run ||
              open.run === job.replyTo ||
              (current.cancel.signal.aborted &&
                (current.stoppedQuestion === undefined ||
                  open.run === current.stoppedQuestion))
            )
              await save(() => {
                if (
                  open.run === job.run &&
                  receipt !== "plain" &&
                  !current.reset &&
                  !current.cancel.signal.aborted
                )
                  delete open.prepared;
                else delete session.questions;
              });
          })
          .finally(() => {
            active.delete(key);
            // The server may offer a job again after a refused check.
            if (job.notification && current.cancel.signal.aborted)
              seen.delete(job.run);
            if (current.removed && !job.notification?.private)
              cleanup(job.link);
          }),
      );
    }
  }
  return {
    start,
    enqueue(job: Job) {
      if (signal.aborted || seen.has(job.run) || !live(job) || expired(job))
        return;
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
        .filter((entry) => !entry.answering && !entry.job.notification)
        .map(({ job, startedAt }) => ({ id: job.run, startedAt }));
    },
    stop(run: string, question?: string | null) {
      for (const current of active.values()) {
        if (
          current.job.run !== run ||
          current.answering ||
          current.cancel.signal.aborted
        )
          continue;
        current.stoppedQuestion = question;
        current.cancel.abort();
      }
      const index = waiting.findIndex((job) => job.run === run);
      if (index < 0) return;
      const [job] = waiting.splice(index, 1);
      if (job.notification) {
        seen.delete(job.run);
        return;
      }
      track(
        job,
        job
          .reply({ text: "", stopped: true, restarted: false })
          .then(() => undefined),
      );
      const session = data.groups[topic(job)];
      if (
        session?.questions &&
        (question === undefined || session.questions.run === question)
      )
        return save(() => {
          delete session.questions;
        });
    },
    fresh(link: string, thread: string | null) {
      if (linked && !linked.has(link)) return;
      const key = topic({ link, thread });
      const current = active.get(key);
      if (current) current.reset = true;
      // Retain the child's identity across a restart until it has exited.
      return save(() => {
        const session = data.groups[key];
        if (!session) return;
        delete session.questions;
        if (current || ownerAlive(data.children[session.id]))
          session.reset = true;
        else delete data.groups[key];
      });
    },
    links(ids?: string[]) {
      if (ids) linked = new Set(ids);
      for (let i = waiting.length - 1; i >= 0; i--) {
        if (live(waiting[i])) continue;
        seen.delete(waiting[i].run);
        waiting.splice(i, 1);
      }
      for (const current of active.values()) {
        if (live(current.job)) continue;
        current.removed = true;
        current.cancel.abort();
      }
      if (!linked) return;
      const known = new Set([
        ...Object.keys(data.groupFolders),
        ...Object.keys(data.groups).map((key) => key.split(":")[0]),
      ]);
      for (const link of known) if (!linked.has(link)) cleanup(link);
    },
    disconnect() {
      linked = undefined;
      // The next stream replays only work that still has a live link.
      for (const job of waiting) seen.delete(job.run);
      waiting.length = 0;
    },
    async settled() {
      await jobs.pending;
      while (tasks.size || cleaning.size)
        await Promise.all([...tasks, ...cleaning.values()]);
    },
  };
}
