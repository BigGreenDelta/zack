import { basename, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import {
  fileAnswerRef,
  fileTransferMs,
  lineFileWaitMs,
} from "@zack/core/file-limit";
import { type ListenerAsk, listenerAsk } from "@zack/core/line-ask";
import { effortName, modelName } from "@zack/core/line-model";
import type { LineQuestion } from "@zack/core/line-question";
import { isLanguage, type PlainKey, t } from "@zack/i18n";
import {
  type Credentials,
  fetchApi,
  NetworkError,
  RemoteError,
  rememberHandle,
  saveJson,
} from "./client.ts";
import { KeychainUnavailable, reconnectAdvice } from "./keychain.ts";
import { AgentFailed, type FollowUps, type LineAgent } from "./line-agents.ts";
import { lineApprovals } from "./line-approvals.ts";
import { type ChoreProgram, runChores } from "./line-chores.ts";
import { lineDrafts } from "./line-drafts.ts";
import { lineEvents } from "./line-events.ts";
import {
  clearLineSpool,
  FileProblem,
  type FileTurn,
  type KeptFile,
  openLineFiles,
  type Snapshots,
  type SpoolFile,
} from "./line-files.ts";
import {
  command,
  interruptedGroups,
  maxTaken,
  promptFor,
} from "./line-follow-ups.ts";
import type { GroupProgram } from "./line-group-claude.ts";
import { lineGroups } from "./line-groups.ts";
import type { PrivateSchedule } from "./line-jobs.ts";
import { splitMarkdown } from "./line-markdown.ts";
import { claudeCommand } from "./line-model.ts";
import {
  askInstruction,
  enqueueQuestion,
  openQuestion,
  questionPrompts,
  repliesTo,
} from "./line-questions.ts";
import { lineSessions } from "./line-sessions.ts";
import {
  cancelQuestions,
  childOwner,
  type LineMessage,
  type LineScope,
  type LineStore,
  newSession,
  ownerAlive,
  type Part,
  type Queued,
} from "./line-state.ts";
import { privateStep } from "./line-steps.ts";
import {
  cutOffNote,
  lineCommandIn,
  oldPrompt,
  pieceLength,
  sameConversation,
  splitAnswer,
} from "./line-text.ts";
import {
  checkAlbum,
  download,
  fileNotice,
  hasFiles,
  lineJson,
  privateHeaders,
  Refused,
  receipt,
  uploadHeaders,
} from "./line-transfer.ts";
import { turnUsage } from "./line-usage.ts";
import { sseFrames } from "./relay-command.ts";

const day = 24 * 60 * 60_000;
export const lineTimings = {
  /** No byte for this long: the connection is dead. */
  silent: 60_000,
  check: 5_000,
  retry: 1_000,
  /** With the 20 % more of `backoff`: the server counts on it (`returnMs`). */
  retryMax: 10_000,
  /** A connection that lasted this long is made anew without a pause. */
  steady: 5_000,
  slowDown: 60_000,
  /** For the person's Allow or Deny. */
  approval: 5 * 60_000,
  fileWait: lineFileWaitMs,
  /** Connected time for one outgoing file, including waits between tries. */
  uploadLimit: 15 * 60_000,
  /** Time for further old messages, or the rest of a long text, to arrive. */
  gather: 1_000,
  /** The pieces of one text reach Zack at most this far apart. */
  apart: 2_000,
};

export type LineOptions = {
  store: LineStore;
  home: string;
  /** Only the built-in programs have a private, validated work folder. */
  folder?: string;
  projects?: string;
  ownSessions?: boolean;
  agent: LineAgent;
  chores?: ChoreProgram;
  draftProgram?: string;
  groups?: (config: string) => GroupProgram;
  minutes: number;
  parallel?: number;
  inbox?: boolean;
  convert?: string;
  followUps?: boolean;
  approvals?: boolean;
  take?: boolean;
  credentials: () => Promise<Credentials | null>;
  /** After a refused sign-in: is it still worth using? */
  recheck: (token: string) => Promise<boolean>;
  signal: AbortSignal;
  log: (line: string) => void;
  timings?: Partial<typeof lineTimings>;
};

const connectHint =
  "Run zack connect on this computer, send your person the approval link, then start zack line again.";
const finals: Record<string, () => RemoteError> = {
  sign_in: () =>
    new RemoteError(
      "unauthorized",
      "Zack no longer accepts this agent's sign-in, so zack line stopped.",
      connectHint,
    ),
  not_agent: () =>
    new RemoteError(
      "forbidden",
      "Only an agent that belongs to a person can listen, so zack line stopped.",
      connectHint,
    ),
  read_only: () =>
    new RemoteError(
      "forbidden",
      "This agent's connection may only read, so zack line stopped.",
      "Run zack connect --access work.",
    ),
  listening: () =>
    new RemoteError(
      "conflict",
      "Another zack line is already listening for this agent.",
      "Stop that one, or take its place with zack line --take.",
    ),
  replaced: () =>
    new RemoteError(
      "conflict",
      "Another zack line took over for this agent, so this one stopped.",
    ),
  no_door: () =>
    new RemoteError(
      "not_found",
      "This Zack server has no Telegram line.",
      "Ask whoever runs it to update it.",
    ),
};

// A server can send arbitrary text in place of a line reason.
const knownReasons = new Set([
  ...Object.keys(finals),
  "credential",
  "not_linked",
  "not_yours",
  "refused",
  "code",
  "unknown",
  "no_agent",
  "files_unavailable",
  "files_off",
  "file_size",
  "file_expired",
  "slow_down",
  "settled",
  "input",
  "internal",
]);
const reasonForLog = (reason: string) =>
  knownReasons.has(reason) ? ` (${reason})` : "";

async function refusal(response: Response): Promise<Error> {
  const body = await lineJson(response);
  if (response.status >= 500 || response.status === 429)
    return new NetworkError(`Zack answered HTTP ${response.status}.`);
  const error = body?.ok === false ? body.error : undefined;
  // Not Zack's own words: a proxy speaks while Zack is away or being updated.
  if (!error?.code && response.status !== 401)
    return new NetworkError(
      `HTTP ${response.status} without an answer from Zack. If this stays, this Zack may have no Telegram line yet.`,
    );
  const reason =
    typeof error?.reason === "string"
      ? error.reason
      : response.status === 401
        ? "sign_in"
        : response.status === 404
          ? "no_door"
          : "input";
  return new Refused(reason);
}

type Waiter = { promise: Promise<void>; wake: () => void };
const waiter = (): Waiter => {
  const { promise, resolve } = Promise.withResolvers<void>();
  return { promise, wake: resolve };
};

// A stopped transfer must not wait for another loop to unlock the keyring.
async function untilAborted<T>(work: Promise<T>, signal?: AbortSignal | null) {
  if (!signal) return work;
  signal.throwIfAborted();
  const { promise, reject } = Promise.withResolvers<never>();
  const stop = () => reject(signal.reason);
  signal.addEventListener("abort", stop);
  try {
    return await Promise.race([work, promise]);
  } finally {
    signal.removeEventListener("abort", stop);
  }
}

/**
 * Listens for the messages of this agent's person, has the agent answer them
 * in order in each thread, and sends the answers. Four loops share the store:
 *
 *   stream   message -> disk            (`/stop` acts here, at once)
 *   confirm  tells Zack that it is on disk
 *   work     runs the oldest available threads; answers go to disk
 *   send     disk -> Zack
 *
 * Every step is on disk before the next one, so each can be repeated: Zack
 * knows a message by its id and an answer by its `ref`.
 */
export async function runLine(options: LineOptions) {
  const { store, agent, log } = options;
  const { data } = store;
  await store.useProgram(agent.name);
  const workspace = options.folder
    ? await openLineFiles(options.folder, options.home)
    : undefined;
  if (!workspace) await clearLineSpool(options.home);
  const busy = new Map<string, Promise<void>>();
  const sessions =
    options.folder && ["Claude Code", "Codex"].includes(agent.name)
      ? lineSessions({
          ...options,
          folder: options.folder,
          defaults: agent.choices,
          running: (key) => running.get(key)?.messages.length ?? 0,
          busy: (key) => busy.has(key),
        })
      : undefined;
  sessions?.migrate();
  for (const [id, owner] of Object.entries(data.children))
    if (!ownerAlive(owner)) delete data.children[id];
  async function workFolder(thread?: string) {
    if (!sessions) return workspace;
    const session = store.session(thread);
    if (!session.place) return workspace;
    await sessions.check(session);
    return openLineFiles(session.place.path, options.home);
  }
  const alive = (file: SpoolFile) => Date.parse(file.expiresAt) > Date.now();
  // A kill after the manifest but before the answer leaves a marked folder.
  // Keep the choices even if the interrupted program does not write them again.
  if (workspace) {
    for (const head of data.queue) {
      if (
        !head.questionTurn ||
        ownerAlive(data.children[store.session(head.thread).id])
      )
        continue;
      const name = head.questionTurn;
      const list = await workFolder(head.thread)
        .then((files) => files?.recover(name))
        .catch(() => {
          log("ignored an invalid question list");
        });
      await store.change(() => {
        if (list) head.recovered = list;
        delete head.questionTurn;
      });
    }
  }
  const keepFiles = new Set(
    data.outbox.flatMap(({ file }) => (file && alive(file) ? [file.key] : [])),
  );
  const protectedTurns = new Set(
    data.queue.flatMap((head) =>
      head.questionTurn ? [head.questionTurn] : [],
    ),
  );
  await workspace?.sweep(keepFiles, protectedTurns);
  if (sessions) {
    const swept = new Set<string>();
    for (const session of [data.session, ...Object.values(data.sessions)]) {
      if (!session.place || swept.has(session.place.path)) continue;
      try {
        await sessions.check(session);
        const project = await openLineFiles(session.place.path, options.home);
        await project.sweep(keepFiles, protectedTurns);
        swept.add(session.place.path);
      } catch {
        /* No longer an allowed project. */
      }
    }
  }
  let ready = false;
  // The stream can go away during an upload or its retry delay.
  let readyAt = 0;
  let connectedMs = 0;
  const connectedTime = () =>
    connectedMs + (ready ? performance.now() - readyAt : 0);
  let enabled = false;
  let sets = false;
  let live = false;
  let promptsEnabled = false;
  let telegram: string | undefined;
  let questionsEnabled = false;
  let usageEnabled = false;
  let sessionsEnabled = false;
  let projectsEnabled = false;
  let linkId: string | undefined;
  let link = new AbortController();
  const wrongProfile = () =>
    new RemoteError(
      "conflict",
      "This listener belongs to another server, person or agent.",
      "Use a fresh profile and an empty agent folder.",
    );
  const timings = { ...lineTimings, ...options.timings };
  const ending = new AbortController();
  const signal = AbortSignal.any([options.signal, ending.signal]);
  signal.addEventListener("abort", () => link.abort());
  let fatal: Error | undefined;
  const fail = (error: Error) => {
    fatal ??= error;
    ending.abort();
  };
  // The head of the outbox can be blocked for longer than a day.
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  function expire(file: SpoolFile) {
    if (!workspace || !alive(file)) return;
    const timer = setTimeout(
      () => {
        timers.delete(file.key);
        void workspace.remove(file.key).catch(fail);
      },
      Math.min(day, Date.parse(file.expiresAt) - Date.now()),
    );
    timers.set(file.key, timer);
  }
  async function remove(file: SpoolFile) {
    clearTimeout(timers.get(file.key));
    timers.delete(file.key);
    await workspace?.remove(file.key);
  }
  for (const part of data.outbox) if (part.file) expire(part.file);

  const bells = { confirm: waiter(), work: waiter(), send: waiter() };
  const ring = (name: keyof typeof bells) => {
    bells[name].wake();
    bells[name] = waiter();
  };
  signal.addEventListener("abort", () => {
    for (const name of ["confirm", "work", "send"] as const) ring(name);
  });
  const pause = (ms: number) =>
    sleep(ms, undefined, { signal }).catch(() => undefined);
  const backoff = (failures: number) => {
    const wait = Math.min(
      timings.retryMax,
      timings.retry * 2 ** Math.min(failures - 1, 5),
    );
    return wait + wait * 0.2 * Math.random();
  };

  /** Names what holds up a loop, at the first and every tenth failure. */
  const held = (what: string, failures: number, error: unknown) => {
    if (failures === 1 || failures % 10 === 0)
      log(
        `could not ${what}, trying again.${error instanceof NetworkError ? ` ${error.message}` : ""}`,
      );
  };

  // The stream, confirmations and answers share one wait for the keyring.
  let reading: Promise<Credentials | null> | undefined;
  async function readCredentials() {
    let delay = 1_000;
    while (!signal.aborted) {
      try {
        return await options.credentials();
      } catch (error) {
        if (!(error instanceof KeychainUnavailable)) throw error;
        if (delay === 1_000)
          log(
            `The keyring is locked or unavailable. Waiting for it to open. ${reconnectAdvice()}`,
          );
        await pause(delay);
        delay = Math.min(30_000, delay * 2);
      }
    }
    throw signal.reason;
  }

  let streamProfile: Pick<Credentials, "url" | "cacheKey"> | undefined;

  function credentialsForRequest() {
    reading ??= readCredentials().finally(() => {
      reading = undefined;
    });
    return reading;
  }

  /** One request. What cannot get better by trying again ends the listener. */
  async function call(path: string, init: RequestInit, timeout?: number) {
    let token = "";
    try {
      const credentials = await untilAborted(
        credentialsForRequest(),
        init.signal,
      );
      if (!credentials) throw finals.sign_in();
      if (data.scope && data.scope.server !== credentials.url) {
        const error = wrongProfile();
        fail(error);
        throw error;
      }
      token = credentials.token;
      if (path.startsWith("stream?"))
        streamProfile = {
          url: credentials.url,
          cacheKey: credentials.cacheKey,
        };
      const response = await fetchApi(
        credentials.url,
        `/api/v1/line/agent/${path}`,
        { ...init, headers: { "x-zack-via": "cli", ...init.headers } },
        credentials,
        timeout,
      );
      if (response.ok) return response;
      throw await refusal(response);
    } catch (error) {
      if (error instanceof RemoteError) {
        // The saved sign-in is gone: nothing to ask the server with.
        if (error.code === "unauthorized") fail(finals.sign_in());
        throw error;
      }
      if (!(error instanceof Refused)) throw error;
      // An access token lasts 15 minutes; one that ran out is renewed.
      if (error.reason === "sign_in") {
        const worth = await options.recheck(token).catch(() => true);
        if (worth) throw new NetworkError("Zack refused an old sign-in.");
      }
      const final =
        Object.hasOwn(finals, error.reason) && finals[error.reason]();
      // An optional route can disappear during a server update.
      if (
        (path === "event" ||
          path === "work/event" ||
          path === "work/answer" ||
          path === "work/schedule" ||
          path === "files/put" ||
          path === "files/get") &&
        ["no_door", "listening"].includes(error.reason)
      )
        throw error;
      if (final) fail(final);
      throw error;
    }
  }
  const post = (path: string, body: unknown, signalForPost = signal) =>
    call(path, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
      signal: signalForPost,
    });

  const parallel = workspace ? (options.parallel ?? 3) : 1;
  let occupied = 0;
  let schedules = false;
  const canSchedule = () =>
    ready &&
    schedules &&
    occupied < parallel &&
    data.queue.every((m) => running.get(m.thread ?? "")?.messages.includes(m));

  const schedule: PrivateSchedule = async (run, target, input) => {
    const stop = input.signal;
    let failures = 0;
    while (!stop.aborted) {
      if (ready && (!schedules || target !== linkId)) return;
      if (!canSchedule()) {
        await untilAborted(bells.work.promise, stop);
        continue;
      }
      // Check the current pin and original prompt after waiting for a slot.
      try {
        const result = await lineJson(
          await post("work/schedule", { run, link: target }, stop),
        );
        if (
          result?.ok !== true ||
          result.data?.prompt !== input.prompt ||
          Object.keys(result.data).length !== 1
        )
          return;
      } catch (error) {
        if (error instanceof Refused && error.reason !== "slow_down") return;
        await sleep(backoff(++failures), undefined, { signal: stop });
        continue;
      }
      stop.throwIfAborted();
      // An interactive message could have arrived during the check.
      if (!canSchedule() || target !== linkId) continue;
      occupied++;
      try {
        let denied = false;
        const answer = await agent.run({
          ...input,
          schedule: true,
          privateChat: agent.ownSetup === true,
          cwd: options.folder,
          language: data.language,
          markdown: true,
          env: { ZACK_LINE_SESSION: input.session.id },
          onDenied: () => {
            denied = true;
          },
        });
        return denied
          ? [answer, own("listener.permissionDenied")]
              .filter(Boolean)
              .join("\n")
          : answer;
      } finally {
        occupied--;
        ring("work");
      }
    }
  };

  const groups =
    options.groups && options.folder && agent.name === "Claude Code"
      ? await lineGroups({
          ...options,
          folder: options.folder,
          make: options.groups,
          canSchedule,
          schedule,
          call,
          signal,
          fail,
          post,
          backoff,
        })
      : undefined;

  const drafts =
    groups && options.draftProgram
      ? lineDrafts(options.draftProgram, post)
      : undefined;

  // confirm ------------------------------------------------------------------

  /** The newest message on disk that Zack does not know about yet. */
  let toConfirm = data.queue.findLast((m) => !m.confirmed)?.id;
  async function confirmLoop() {
    let failures = 0;
    while (!signal.aborted) {
      const id = toConfirm;
      if (!ready || !id) {
        await bells.confirm.promise;
        continue;
      }
      // Confirms every earlier one too, and all of these are earlier.
      const at = data.queue.findIndex((m) => m.id === id);
      const earlier = data.queue
        .slice(0, at < 0 ? undefined : at + 1)
        .filter((m) => !m.confirmed);
      try {
        await post("taken", { id });
      } catch (error) {
        if (signal.aborted) return;
        if (!(error instanceof Refused) || error.reason === "slow_down") {
          failures += 1;
          held("confirm a message", failures, error);
          await pause(backoff(failures));
          continue;
        }
        // Zack does not know this message (any more): it cannot come again.
        log("could not confirm a message");
      }
      failures = 0;
      if (toConfirm === id) toConfirm = undefined;
      if (earlier.length)
        await store.change(() => {
          for (const message of earlier) message.confirmed = true;
        });
      ring("work");
    }
  }

  // work ---------------------------------------------------------------------

  const followUps = !!agent.followUps && options.followUps !== false;
  type Run = {
    parent: Queued;
    taken: string[];
    scoped: boolean;
    privateReply: boolean;
    id: string;
    startedAt: string;
    messages: Queued[];
    abort: AbortController;
    said: string[];
    usage?: ReturnType<typeof turnUsage>;
  };
  const running = new Map<string, Run>();
  let events: ReturnType<typeof lineEvents> | undefined;
  const approvals = lineApprovals(timings.approval, () => events?.changed());
  function openEvents() {
    return lineEvents({
      instance: data.instance,
      followUps,
      choices: agent.choices,
      commands: usageEnabled ? agent.commands : undefined,
      sessions: sessionsEnabled,
      folders: sessionsEnabled && !!options.projects,
      projects: projectsEnabled,
      program: agent.name === "Codex" ? "codex" : "claude",
      runs: () =>
        Array.from(running.values(), ({ id, startedAt, taken }) => ({
          id,
          ...(taken.length && { taken: [...taken] }),
          startedAt,
        })),
      approvals: approvals.list,
      backoff,
      async post(body, stop) {
        const response = await lineJson(await post("event", body, stop));
        if (response?.ok !== true || typeof response.data?.sent !== "boolean")
          throw new NetworkError("Zack did not confirm the event.");
        // The bot is too old to show them.
        if (response.data.approvals === false) approvals.refuse();
      },
    });
  }
  function ended(run: Run) {
    const key = run.messages[0].thread ?? "";
    if (running.get(key) !== run) return;
    running.delete(key);
    events?.changed();
  }
  const own = (key: PlainKey) => t(data.language, key);
  const sessionCommand = (message: Queued) =>
    usageEnabled &&
    !!agent.commands?.length &&
    message.from === "telegram" &&
    !!message.linkId &&
    !message.pick &&
    !message.context &&
    !hasFiles(message) &&
    claudeCommand(message.text);
  const isOld = (message: LineMessage) =>
    Date.now() - Date.parse(message.at) > day;

  const privateChat = (message: LineMessage) =>
    !!workspace &&
    sets &&
    !!linkId &&
    message.linkId === linkId &&
    message.from === "telegram" &&
    message.chat === "private";

  function parts(
    parent: LineMessage,
    answer: string,
    scoped = false,
    markdown = "",
    privateReply = false,
  ): Part[] {
    const { id, linkId } = parent;
    const formatted = splitMarkdown(markdown);
    const personal =
      scoped && (privateReply || agent.ownSetup) && parent.chat === "private";
    return [...formatted, ...splitAnswer(answer)].map((text, index) => ({
      ...(index < formatted.length && { format: "md" as const }),
      ref: `${id}.${index + 1}`,
      thread: parent.thread,
      replyTo: id,
      linkId,
      ...(personal && { private: true as const }),
      ...(scoped
        ? {
            text: own(personal ? "line.telegramReply" : "line.fileNotice"),
            scopedText: text,
          }
        : { text }),
    }));
  }

  /** Commit the snapshot reference and the done ids in the same write. */
  async function finish(
    messages: Queued[],
    answer: string,
    {
      parent = messages[messages.length - 1],
      snapshots,
      privateReply,
      unsafe,
      resume,
      markdown,
      questions,
      usage,
    }: {
      parent?: Queued;
      snapshots?: Snapshots;
      privateReply?: boolean;
      unsafe?: boolean;
      resume?: boolean;
      markdown?: string;
      questions?: LineQuestion[];
      usage?: Run["usage"];
    } = {},
  ) {
    if (messages[0]?.restarted) {
      const notice = own("listener.conversationGone");
      if (markdown) markdown = `${notice}\n${markdown}`;
      else answer = `${notice}\n${answer}`;
    }
    const outgoing = parts(
      parent,
      answer,
      hasFiles(parent) || !!snapshots || unsafe,
      markdown,
      privateReply,
    );
    if (resume && outgoing.length) outgoing[outgoing.length - 1].resume = true;
    if (snapshots) {
      const { files, missing } = snapshots;
      const noticeNumber = outgoing.length + 1;
      const destination = {
        thread: parent.thread,
        replyTo: parent.id,
        linkId: parent.linkId,
        text: own("line.fileNotice"),
      };
      for (const [index, file] of files.entries()) {
        expire(file);
        const set =
          files.length > 1 ? { n: index + 1, of: files.length } : undefined;
        outgoing.push({
          ...destination,
          ref: fileAnswerRef(parent.id, set),
          file,
          set,
          noticeNumber,
        });
      }
      if (missing.length)
        outgoing.push({
          ...destination,
          ref: `${parent.id}.${noticeNumber}`,
          missing,
        });
    }
    await store.change((state) => {
      state.queue = state.queue.filter((m) => !messages.includes(m));
      state.done.push(...messages.map((m) => m.id));
      state.outbox.push(...outgoing);
      // Leave room for the failure notice if an upload cannot be delivered.
      if (questions)
        enqueueQuestion(
          state,
          parent,
          questions,
          outgoing.length + 1,
          !!unsafe || !!snapshots,
          (!!privateReply || !!agent.ownSetup) && parent.chat === "private",
        );
      const last = state.outbox.at(-1);
      if (usage && last?.replyTo === parent.id) last.used = usage.read();
    });
    ring("send");
  }

  const stale = (reason: string) =>
    ["unknown", "not_linked", "not_yours"].includes(reason);

  async function fetchInputs(
    turn: FileTurn,
    message: LineMessage,
    stop: AbortSignal,
  ) {
    for (const file of message.files ?? []) {
      stop.throwIfAborted();
      const keep =
        telegram && message.linkId === linkId
          ? {
              telegram,
              saved: file.kept,
              convert: options.convert
                ? { command: options.convert, stop, log }
                : undefined,
              save: async (saved: KeptFile) => {
                stop.throwIfAborted();
                await store
                  .change(() => {
                    file.kept = saved;
                  })
                  .catch((error) => {
                    fail(error);
                    throw error;
                  });
                stop.throwIfAborted();
              },
            }
          : undefined;
      const input = {
        ...file,
        inline: promptsEnabled && message.fileText && privateChat(message),
      };
      if (keep?.saved && (await turn.restore(input, keep))) continue;
      let failures = 0;
      for (;;) {
        stop.throwIfAborted();
        let bytes: Uint8Array;
        try {
          const response = await call(
            "files/get",
            {
              method: "POST",
              headers: {
                ...privateHeaders,
                "content-type": "application/json",
              },
              body: JSON.stringify({
                linkId: message.linkId,
                messageId: message.id,
                id: file.id,
              }),
              signal: stop,
            },
            fileTransferMs,
          );
          bytes = await download(response, file.size);
        } catch (error) {
          stop.throwIfAborted();
          if (error instanceof Refused && error.reason !== "slow_down")
            throw error;
          failures += 1;
          held("download a file", failures, undefined);
          await sleep(
            error instanceof Refused ? timings.slowDown : backoff(failures),
            undefined,
            { signal: stop },
          );
          continue;
        }
        stop.throwIfAborted();
        await turn.add(input, bytes, keep);
        break;
      }
    }
  }

  const expiresAt = (message: LineMessage) =>
    hasFiles(message)
      ? Math.min(
          Date.parse(message.at) + day,
          Date.parse(message.expiresAt ?? ""),
        )
      : Infinity;

  async function answer(
    first: Queued[],
    summary?: string,
    retry: Queued[][] = [],
  ) {
    const [head] = first;
    const parent = first[first.length - 1];
    const native =
      sessionCommand(head) && !summary && first.length === 1 && !retry.length;
    const groups = [first, ...retry];
    const messages = groups.flat();
    // Existing work already waits for its own turn. Only later arrivals can join.
    const session = store.session(head.thread);
    const personal =
      agent.ownSetup === true &&
      messages.every(privateChat) &&
      (!head.context || head.context.replies.flat().every(privateChat));
    const ownCommand =
      personal &&
      promptsEnabled &&
      head.ownCommand &&
      !native &&
      !summary &&
      !head.pick &&
      !head.context &&
      !head.replyTo &&
      !head.excerpt &&
      !hasFiles(head) &&
      !head.runs &&
      messages.length === 1
        ? head.text
        : undefined;
    const record = data.library[`${data.program}:${session.id}`];
    const privateSession =
      !!session.place || !!record?.terminal || !!record?.origin;
    const here = canUseProject(head);
    const pending = openQuestion(data, head.thread);
    const accepting =
      followUps &&
      !pending &&
      head.from === "telegram" &&
      !summary &&
      !command(head);
    const backlogged = accepting && inThread(head).length > messages.length;
    const abort = new AbortController();
    // Replies can repeat any file content or selected caption the program saw.
    const quoted = (m: LineMessage) => !!(m.fileText || m.excerpt);
    const current: Run = {
      id: parent.id,
      parent,
      taken: [],
      privateReply:
        messages.some(quoted) || !!head.context?.replies.flat().some(quoted),
      scoped:
        personal ||
        (privateSession && here) ||
        native ||
        messages.some((m) => hasFiles(m) || m.excerpt) ||
        !!head.context ||
        !!head.pick,
      startedAt: new Date().toISOString(),
      messages,
      abort,
      said: [],
    };
    running.set(head.thread ?? "", current);
    events?.changed();
    const limit = AbortSignal.timeout(options.minutes * 60_000);
    const deadline = new AbortController();
    let expires = Infinity;
    let timer: ReturnType<typeof setTimeout> | undefined;
    function includeExpiry(message: Queued) {
      const at = expiresAt(message);
      if (at >= expires) return;
      expires = at;
      clearTimeout(timer);
      if (Number.isFinite(at))
        timer = setTimeout(
          () => deadline.abort(),
          Math.max(0, Math.min(day, at - Date.now())),
        );
    }
    for (const message of messages) includeExpiry(message);
    const expired = () => !(expires > Date.now());
    const stop = AbortSignal.any([
      signal,
      abort.signal,
      limit,
      deadline.signal,
    ]);
    const started = Date.now();
    let turn: FileTurn | undefined;
    let snapshots: Snapshots | undefined;
    let denied = false;
    const approving = personal && !native && approvals.ready;
    let unsafe = false;
    let markdown = "";
    let questions: LineQuestion[] | undefined;

    function taken(pieces: Queued[]) {
      if (stop.aborted) return;
      current.taken.push(...pieces.map((piece) => piece.id));
      events?.now();
    }

    const feed: FollowUps = async (write, closed) => {
      if (backlogged) return;
      const reading = AbortSignal.any([stop, closed]);
      let count = messages.length - first.length;
      while (!reading.aborted && count < maxTaken) {
        const next = inThread(head)[first.length + count];
        if (!ready || !next?.confirmed) {
          await untilAborted(bells.work.promise, reading).catch(
            () => undefined,
          );
          continue;
        }
        if (
          !events ||
          next.from !== "telegram" ||
          !sameConversation(head, next) ||
          (personal && !privateChat(next)) ||
          isOld(next) ||
          next.runs ||
          next.pick ||
          command(next)
        )
          return;
        const pieces = hasFiles(next)
          ? [next]
          : await withPieces(next, reading, (m) => !!m.pick || command(m));
        if (reading.aborted || count + pieces.length > maxTaken) return;
        if (quoted(next)) current.privateReply = true;
        if (next.excerpt) current.scoped = true;
        const start = turn?.files.inputs.length ?? 0;
        if (hasFiles(next)) {
          if (
            !turn ||
            !enabled ||
            checkAlbum(next) ||
            start + (next.files?.length ?? 0) > 10 ||
            !(expiresAt(next) > Date.now())
          )
            return;
          // The program can read a file as soon as it lands in the folder.
          current.scoped = true;
          events.discardLive(current.id);
          try {
            await fetchInputs(turn, next, reading);
          } catch {
            // Leave the message queued. Its own turn can retry or explain.
            return;
          }
        }
        const prompt = promptFor(
          pieces,
          hasFiles(next) ? turn?.files : undefined,
          start,
        );
        // A kill can fall between a write to stdin and its replay. Save the
        // group first, but do not consume any message until its UUID returns.
        groups.push(pieces);
        await store.change(() => {
          head.offered = groups.map((group) => group.map((m) => m.id));
        });
        if (
          reading.aborted ||
          !ready ||
          !events ||
          !(expiresAt(next) > Date.now())
        )
          return;
        if (
          !write(prompt, () => {
            if (stop.aborted) return;
            messages.push(...pieces);
            taken(pieces);
          })
        )
          return;
        includeExpiry(next);
        count += pieces.length;
      }
    };

    async function run() {
      if (privateSession && !here)
        throw new AgentFailed(
          session.place
            ? "listener.folderGone"
            : "listener.terminalUnavailable",
        );
      while (ownerAlive(data.children[session.id]))
        await sleep(200, undefined, { signal: stop });
      for (const message of messages) {
        if (!hasFiles(message)) continue;
        const error = checkAlbum(message);
        if (error) return own(fileNotice(error));
        if (expired()) return own("line.fileExpired");
        if (!enabled) return own("line.filesOff");
      }
      const directory = await workFolder(head.thread);
      if (directory && head.questionTurn) {
        const name = head.questionTurn;
        const list = await directory.recover(name).catch(() => undefined);
        await store.change(() => {
          if (list) head.recovered = list;
          delete head.questionTurn;
        });
        await directory.clean(name);
      }
      if (directory && !native) turn = await directory.start();
      const files =
        enabled && head.linkId && !summary ? turn?.files : undefined;
      const context = head.context;
      const prompts = context
        ? await questionPrompts(context, files, async (prior) => {
            // File expiry never closes later questions.
            if (!files || !turn) return own("line.filesOff");
            if (!(expiresAt(prior) > Date.now()))
              return own("line.fileExpired");
            try {
              await fetchInputs(turn, prior, stop);
            } catch (error) {
              // A missing file must not cost the other answers.
              stop.throwIfAborted();
              return own(
                error instanceof FileProblem
                  ? error.sentence
                  : "line.fileInvalid",
              );
            }
          })
        : [];
      for (const pieces of groups) {
        const start = files?.inputs.length ?? 0;
        if (turn) await fetchInputs(turn, pieces[0], stop);
        prompts.push(
          promptFor(
            context && pieces === first
              ? [{ ...head, replyTo: null }, ...pieces.slice(1)]
              : pieces,
            files,
            start,
          ),
        );
      }
      stop.throwIfAborted();
      if (expired()) return own("line.fileExpired");
      const ask =
        questionsEnabled &&
        !head.recovered &&
        !pending &&
        !summary &&
        head.from === "telegram" &&
        head.linkId
          ? turn
          : undefined;
      if (ask) prompts.push(askInstruction(ask.questionPath));
      const prompt = summary ?? prompts.join("\n\n");
      const interrupted = head.runs > 0;
      const missing = await sessions?.check(
        session,
        sessionsEnabled,
        interrupted,
      );
      stop.throwIfAborted();
      function restart() {
        const lost = session.started;
        delete data.children[session.id];
        store.keepTotal(session);
        delete session.total;
        Object.assign(session, newSession(session.place));
        // Nothing was said yet if only the file of a stopped start is there.
        if (lost) head.restarted = true;
      }
      await store
        .change(() => {
          if (missing) restart();
          if (ask) head.questionTurn = ask.questionPath.split("/")[0];
          for (const message of messages) message.runs += 1;
        })
        .catch((error) => {
          fail(error);
          throw error;
        });
      stop.throwIfAborted();
      if (expired()) return own("line.fileExpired");
      const resumePath = await sessions?.resumePath(session);
      const formatted = !!events && (!native || head.text === "/context");
      // App turns advance the same Codex totals even without a bot receipt.
      const invoke = (cwd?: string) => {
        const usage = turnUsage(session);
        if (usageEnabled && head.from === "telegram" && head.linkId)
          current.usage = usage;
        return agent.run({
          privateChat: personal,
          onDenied: () => {
            denied = true;
          },
          onPermission: approving
            ? (call) =>
                approvals.ask(
                  current.id,
                  session.place
                    ? {
                        name: basename(session.place.path),
                        path: session.place.path,
                      }
                    : {
                        name: own("listener.ownFolder"),
                        path: options.folder ?? "",
                      },
                  call,
                )
            : undefined,
          cwd,
          project: session.place?.path,
          beforeInput: async (pid) => {
            if (stop.aborted) return;
            await store
              .change(() => {
                data.children[session.id] = childOwner(pid);
              })
              .catch((error) => {
                fail(error);
                throw error;
              });
          },
          usage,
          language: data.language,
          command: native,
          ownCommand,
          model: head.model,
          effort: head.effort,
          markdown: formatted,
          followUps:
            accepting && formatted
              ? (write, closed) => feed(write, closed).catch(fail)
              : undefined,
          onReplay: retry.length ? () => taken(retry.flat()) : undefined,
          onAnswered: (text) => {
            if (formatted) markdown = text;
          },
          prompt: native
            ? head.text
            : interrupted && !summary
              ? `${cutOffNote}\n\n${prompt}`
              : prompt,
          files,
          session: { ...session, resumePath },
          onLive:
            live &&
            !native &&
            !summary &&
            !head.context &&
            !head.pick &&
            messages.every((m) => m.live && privateChat(m) && !hasFiles(m))
              ? (text) => {
                  if (
                    live &&
                    !stop.aborted &&
                    !files?.inputs.length &&
                    privateChat(head)
                  )
                    events?.live(current.id, text);
                }
              : undefined,
          onSaid: (text) => {
            if (!native && !stop.aborted && workspace) current.said.push(text);
          },
          onStep: (step) => {
            if (native || stop.aborted || !events) return;
            // A summary can quote the name or caption of an attachment.
            if (!current.scoped) events.step(current.id, step);
            else if (!step.said)
              events.step(
                current.id,
                personal
                  ? privateStep(step.name)
                  : { name: step.name, text: "" },
              );
          },
          onSession: async (id) => {
            if (!stop.aborted && store.session(head.thread) === session)
              await store.change(() => {
                if (id !== session.id && data.children[session.id]) {
                  data.children[id] = data.children[session.id];
                  delete data.children[session.id];
                }
                sessions?.remember(session, id, head);
                session.id = id;
                session.started = true;
              });
          },
          signal: stop,
          env: {
            ZACK_LINE_SESSION: session.id,
            ZACK_LINE_MESSAGE: current.id,
          },
        });
      };
      const launch = () =>
        session.place && directory
          ? directory.runHere(session.place.stamp, invoke)
          : invoke();
      const result = await launch().catch(async (error) => {
        // The file can disappear after the check, or the server may be older.
        if (
          !sessions ||
          !(error instanceof AgentFailed) ||
          error.sentence !== "listener.codexLost"
        )
          throw error;
        stop.throwIfAborted();
        await store.change(restart);
        stop.throwIfAborted();
        return launch();
      });
      stop.throwIfAborted();
      if (expired()) return own("line.fileExpired");
      if (formatted) markdown = result;
      questions = head.recovered;
      if (ask) {
        try {
          questions = await ask.questions();
        } catch {
          log("ignored an invalid question list");
        }
      }
      if (turn && files) {
        try {
          snapshots = await turn.snapshot(sets);
        } catch (error) {
          unsafe = true;
          const notice = own(
            error instanceof FileProblem ? error.sentence : "line.fileUnsafe",
          );
          if (formatted) return notice;
          return `${result.trim()}\n\n${notice}`;
        }
      }
      log(
        `answered after ${Math.round((Date.now() - started) / 1000)} s, ${result.length} characters`,
      );
      if (denied) {
        const notice = own(
          approving ? "listener.notAllowed" : "listener.permissionDenied",
        );
        return formatted ? notice : [result, notice].filter(Boolean).join("\n");
      }
      if (!questions && !snapshots && !result.trim())
        return own("listener.noWords");
      return formatted ? "" : result;
    }

    async function closeTurn() {
      if (signal.aborted && head.questionTurn && data.queue.includes(head))
        return;
      await turn?.close().catch(() => log("could not clear a turn folder"));
      turn = undefined;
    }

    let text: string;
    let resume = false;
    try {
      text = await run();
    } catch (error) {
      if (error instanceof Refused) {
        text = stale(error.reason) ? "" : own(fileNotice(error.reason));
      } else {
        const sentence =
          error instanceof AgentFailed || error instanceof FileProblem
            ? error.sentence
            : hasFiles(head) && !head.runs
              ? "line.fileInvalid"
              : "listener.notStarted";
        text = own(sentence);
        resume = sentence === "listener.cutOff";
        // A finished answer keeps its file and its questions too.
        if (markdown && !stop.aborted) {
          snapshots = await turn?.snapshot(sets).catch(() => undefined);
          questions = head.questionTurn
            ? await turn?.questions().catch(() => undefined)
            : head.recovered;
        }
        // Program diagnostics can quote a prompt or a step.
        if (!stop.aborted) {
          const detail = error instanceof AgentFailed ? error.logDetail : "";
          log(`failed (${sentence})${detail}`);
        }
      }
    } finally {
      if (!ownerAlive(data.children[session.id]))
        delete data.children[session.id];
      if (
        session.draft &&
        sessions &&
        !ownerAlive(data.children[session.id]) &&
        store.session(head.thread) === session
      )
        await sessions.applyTitle(session);
      if (!questions) await closeTurn();
      clearTimeout(timer);
    }
    try {
      // A stop has its own answer. A shutdown leaves the turn on disk.
      if (stop.aborted || (current.scoped && !head.fileError && expired())) {
        for (const file of snapshots?.files ?? [])
          await workspace?.remove(file.key);
        if (signal.aborted || abort.signal.aborted) {
          await store.saved();
          ended(current);
          return;
        }
        snapshots = undefined;
        questions = undefined;
        markdown = "";
        resume = !expired() && !deadline.signal.aborted;
        text = resume
          ? t(data.language, "listener.tooLong", { minutes: options.minutes })
          : own("line.fileExpired");
      }
      if (resume && events) markdown = current.said.join("\n\n");
      await finish(messages, text, {
        parent,
        snapshots,
        unsafe: unsafe || current.scoped,
        privateReply: current.privateReply,
        resume,
        markdown,
        questions,
        usage: current.usage,
      });
      ended(current);
    } finally {
      // Commit the question and its parent before removing the manifest.
      if (turn) await closeTurn();
    }
  }

  /** Words of a project or terminal session only go to the linked chat. */
  const canUseProject = (head: Queued) =>
    sessionsEnabled && !!head.linkId && head.from === "telegram";

  const inThread = (head: Queued) =>
    data.queue.filter((message) => message.thread === head.thread);

  /** The rest of a long text that was cut on its way here, waited for. */
  async function withPieces(
    head: Queued,
    reading = signal,
    isCommand = (message: Queued) =>
      !!message.pick ||
      !!lineCommandIn(message.text) ||
      sessionCommand(message),
  ) {
    const pieces = [head];
    const open = openQuestion(data, head.thread);
    if (head.text.length <= pieceLength) return pieces;
    for (let seen = 0; seen !== inThread(head).length && !reading.aborted; ) {
      seen = inThread(head).length;
      await sleep(timings.gather, undefined, { signal: reading }).catch(
        () => undefined,
      );
    }
    const queue = inThread(head);
    for (const next of queue.slice(queue.indexOf(head) + 1)) {
      const gap =
        Date.parse(next.at) - Date.parse(pieces[pieces.length - 1].at);
      if (
        !next.confirmed ||
        hasFiles(next) ||
        !sameConversation(head, next) ||
        isCommand(next) ||
        head.ownCommand ||
        next.ownCommand ||
        next.excerpt ||
        (open && repliesTo(head, open) !== repliesTo(next, open)) ||
        next.from !== head.from ||
        gap > timings.apart ||
        (next.replyTo && next.replyTo.id !== head.replyTo?.id)
      )
        break;
      pieces.push(next);
    }
    return pieces;
  }

  const cutOff = (messages: Queued[]) =>
    finish(messages, own("listener.cutOff"), { resume: true });

  async function reset(head: Queued) {
    // A folder that cannot be used here must not hold the next conversation.
    const { place } = store.session(head.thread);
    const keep =
      !place || (canUseProject(head) && !!(await sessions?.valid(place)));
    await store.freshSession(head.thread, keep);
    if (data.queue.includes(head))
      await finish(
        [head],
        own(keep ? "listener.newConversation" : "listener.newInOwnFolder"),
      );
  }

  async function work(head: Queued) {
    const open = openQuestion(data, head.thread);
    if (sessionCommand(head)) {
      if (head.runs >= 3) await cutOff([head]);
      else await answer([head]);
      return;
    }
    if (open && repliesTo(head, open)) {
      if (hasFiles(head)) {
        const count = open.replies
          .flat()
          .reduce(
            (sum, m) => sum + (m.files?.length ?? 0),
            head.files?.length ?? 0,
          );
        const error =
          checkAlbum(head) ??
          (count > 10
            ? "file_size"
            : !enabled
              ? "files_off"
              : !(expiresAt(head) > Date.now())
                ? "file_expired"
                : undefined);
        if (error) return finish([head], own(fileNotice(error)));
      }
      const pieces = hasFiles(head) ? [head] : await withPieces(head);
      if (!ready || signal.aborted || !data.queue.includes(head)) return;
      if (open.replies.length + 1 < open.list.length) {
        const parent = pieces[pieces.length - 1];
        await store.change((state) => {
          state.queue = state.queue.filter((m) => !pieces.includes(m));
          state.done.push(...pieces.map((m) => m.id));
          enqueueQuestion(state, parent, open.list, 1, true, !!open.private, [
            ...open.replies,
            pieces,
          ]);
        });
        ring("send");
        return;
      }
      await store.change((state) => {
        head.context = open;
        cancelQuestions(state, head.thread);
      });
      if (!ready || signal.aborted || !data.queue.includes(head)) return;
      await answer(pieces);
      return;
    }
    const retry = head.offered && interruptedGroups(inThread(head));
    if (retry?.length && (head.context || !retry.flat().some(isOld))) {
      const [first, ...rest] = retry;
      // Later additions have had fewer tries. Leave them in the queue.
      if (head.runs >= 3) await cutOff(first);
      else await answer(first, undefined, rest);
      return;
    }
    if (hasFiles(head)) {
      if (head.runs >= 3) await cutOff([head]);
      else await answer([head]);
      return;
    }
    if (isOld(head) && !head.context) {
      await pause(timings.gather);
      const queue = inThread(head);
      if (signal.aborted || !ready || queue[0] !== head) return;
      const next = queue.findIndex(
        (m) =>
          !m.confirmed ||
          hasFiles(m) ||
          !sameConversation(head, m) ||
          sessionCommand(m) ||
          (open && repliesTo(m, open)) ||
          !isOld(m),
      );
      const old = queue.slice(0, next < 0 ? undefined : next);
      const asked = old.filter((m) => m.pick || !lineCommandIn(m.text));
      const spent = asked.filter((m) => m.runs >= 3);
      if (spent.length) await cutOff(spent);
      else if (asked.length) await answer(old, oldPrompt(asked));
      else
        await store.change((state) => {
          state.queue = state.queue.filter((m) => !old.includes(m));
          state.done.push(...old.map((m) => m.id));
        });
    } else {
      const pieces = await withPieces(head);
      // Stopped, by the person or the computer, while this waited.
      if (!ready || signal.aborted || !data.queue.includes(head)) return;
      if (head.runs >= 3) await cutOff(pieces);
      else await answer(pieces);
    }
  }

  async function workLoop() {
    // Keep the slot through gathering and child cleanup, even after Stop.
    try {
      while (!signal.aborted) {
        if (ready) {
          const seen = new Set(busy.keys());
          const waiting: Queued[] = [];
          for (const head of data.queue) {
            const key = head.thread ?? "";
            if (seen.has(key)) continue;
            seen.add(key);
            if (!head.confirmed) continue;
            const open = openQuestion(data, head.thread);
            const fresh =
              !hasFiles(head) &&
              !head.pick &&
              (!isOld(head) || !!open) &&
              lineCommandIn(head.text) === "new";
            if (
              !fresh &&
              open &&
              !open.sent &&
              data.outbox.some((p) => p.ref === open.ref)
            )
              continue;
            const collecting =
              open &&
              !sessionCommand(head) &&
              repliesTo(head, open) &&
              open.replies.length + 1 < open.list.length;
            const needsSlot = !fresh && !collecting;
            if (!needsSlot || occupied < parallel) {
              if (needsSlot) occupied++;
              const task = (fresh ? reset(head) : work(head))
                .catch(fail)
                .finally(() => {
                  if (needsSlot) occupied--;
                  busy.delete(key);
                  ring("work");
                });
              busy.set(key, task);
            } else if (
              !head.notified &&
              !isOld(head) &&
              (hasFiles(head) || head.pick || !lineCommandIn(head.text))
            ) {
              waiting.push(head);
            }
          }
          if (waiting.length) {
            await store.change((state) => {
              for (const head of waiting) {
                head.notified = true;
                state.outbox.push({
                  ref: `${head.id}.waiting`,
                  replyTo: head.id,
                  linkId: head.linkId,
                  thread: head.thread,
                  text: own("listener.waiting"),
                });
              }
            });
            ring("send");
            continue;
          }
          if (canSchedule()) groups?.start();
        }
        await bells.work.promise;
      }
    } catch (error) {
      fail(error instanceof Error ? error : new Error("Could not queue work."));
    } finally {
      await Promise.all(busy.values());
    }
  }

  // send ---------------------------------------------------------------------

  async function deliver(part: Part, uploadUntil: number) {
    const { linkId, replyTo, ref, file, scopedText, text } = part;
    const metadata = events
      ? {
          resume: part.resume,
          ...(usageEnabled && { used: part.used }),
          format: part.format,
          ...(questionsEnabled && { question: part.question }),
        }
      : {};
    if (!file && !part.missing && scopedText === undefined) {
      return receipt(
        await post(
          "answer",
          { replyTo, ref, text, ...metadata },
          linkId ? link.signal : signal,
        ),
      );
    }
    if (!replyTo || !linkId || !workspace) throw new Refused("unknown");
    const stop = link.signal;
    if (!file) {
      return receipt(
        await post(
          "files/text",
          {
            linkId,
            replyTo,
            ref,
            // An older server would put the names in the ordinary DM.
            text: part.missing
              ? t(data.language, "line.fileMissing", {
                  files: part.missing
                    .map(({ n, name }) => (sets && name ? name : `#${n}`))
                    .join(", "),
                })
              : scopedText,
            ...((part.private || (part.missing && sets)) && { private: true }),
            ...metadata,
          },
          stop,
        ),
      );
    }
    if (!enabled) throw new Refused("files_off");
    if (!sets && part.set && part.set.n > 1) throw new Refused("input");
    const remaining = Date.parse(file.expiresAt) - Date.now();
    if (!(remaining > 0)) throw new Refused("file_expired");
    const left = Math.ceil(uploadUntil - connectedTime());
    if (left <= 0) throw new Refused("files_unavailable");
    const expiry = AbortSignal.timeout(Math.min(day, remaining, left));
    const body = await workspace.read(file).catch(() => {
      throw new Refused("input");
    });
    await receipt(
      await call(
        "files/answer",
        {
          method: "POST",
          headers: uploadHeaders({
            ...part,
            set: sets ? part.set : undefined,
            used: usageEnabled ? part.used : undefined,
          }),
          body,
          signal: AbortSignal.any([stop, expiry]),
        },
        fileTransferMs,
      ),
    );
  }

  async function sendLoop() {
    const busy = new Map<string | undefined, Promise<void>>();
    let uploads = 0;
    let told = false;
    while (!signal.aborted) {
      if (ready) {
        if (sets) told = false;
        const seen = new Set(busy.keys());
        const held = new Set<string | undefined>();
        for (const part of data.outbox) {
          const { thread, file } = part;
          // An older server refuses the mark and publishes unmarked text in
          // the DM. Keep the whole reply and let later ones pass.
          if (part.private && !sets) {
            held.add(part.replyTo);
            if (!told)
              log(
                "private answers wait: this Zack server cannot deliver them. Update it.",
              );
            told = true;
          }
          if (held.has(part.replyTo) || seen.has(thread)) continue;
          seen.add(thread);
          // Only the first part in a thread may send. Files load into memory.
          if (file && uploads >= 2) continue;
          if (file) uploads++;
          const task = sendPart(part)
            .catch(fail)
            .finally(() => {
              if (file) uploads--;
              busy.delete(thread);
              ring("send");
            });
          busy.set(thread, task);
        }
      }
      await bells.send.promise;
    }
    await Promise.all(busy.values());
  }

  async function sendPart(part: Part) {
    let waitUntil: number | undefined;
    const uploadUntil = part.file
      ? connectedTime() + timings.uploadLimit
      : Infinity;
    let failures = 0;
    while (!signal.aborted && data.outbox.includes(part)) {
      if (!ready) {
        await bells.send.promise;
        continue;
      }
      if (part.private && !sets) return;
      // Another answer may have joined the outbox while we sent the last one.
      await store.saved();
      if (
        !ready ||
        (part.private && !sets) ||
        signal.aborted ||
        !data.outbox.includes(part)
      )
        continue;
      let notice: Part | undefined;
      let sent: Awaited<ReturnType<typeof deliver>>;
      try {
        sent = await deliver(part, uploadUntil);
      } catch (error) {
        if (signal.aborted) return;
        if (!data.outbox.includes(part)) continue;
        let reason: string;
        if (error instanceof Refused) {
          reason = error.reason;
          if (reason === "slow_down") {
            // A server restart can renew its window. Bound our own wait too.
            if (part.file) waitUntil ??= connectedTime() + timings.fileWait;
            const left =
              waitUntil === undefined
                ? Infinity
                : Math.min(
                    waitUntil - connectedTime(),
                    uploadUntil - connectedTime(),
                  );
            if (left > 0) {
              // A fractional last wait can wake early and send an extra retry.
              const retryAt =
                connectedTime() + Math.min(left, timings.slowDown);
              do {
                await pause(Math.ceil(retryAt - connectedTime()));
              } while (ready && !signal.aborted && connectedTime() < retryAt);
              continue;
            }
            reason = "files_unavailable";
          }
        } else {
          if (!ready) continue;
          failures += 1;
          const left = uploadUntil - connectedTime();
          if (!part.file || (failures < 10 && left > 0)) {
            held("send an answer", failures, part.linkId ? undefined : error);
            await pause(Math.min(left, backoff(failures)));
            continue;
          }
          // A proxy may refuse this file forever. Let later answers through.
          reason = "files_unavailable";
        }
        if (part.file && !stale(reason)) {
          notice = {
            ref: `${part.replyTo}.${part.noticeNumber ?? 1}`,
            used: part.used,
            thread: part.thread,
            text: own("line.fileNotice"),
            ...(part.set ||
            data.outbox.some(
              (other) => other.replyTo === part.replyTo && other.missing,
            )
              ? { missing: [{ n: part.set?.n ?? 1, name: part.file.name }] }
              : { scopedText: own(fileNotice(reason, true)) }),
            linkId: part.linkId,
            replyTo: part.replyTo,
          };
        } else if (!part.thread && !part.linkId && part.replyTo) {
          // An ordinary answer still counts if the parent is gone.
          await store.change(() => {
            part.replyTo = undefined;
          });
          continue;
        } else if (!part.file)
          log(`Zack refused a part of an answer${reasonForLog(reason)}`);
      }
      const index = data.outbox.indexOf(part);
      if (index < 0) continue;
      await store.change((state) => {
        state.outbox.splice(index, 1);
        if (notice?.missing) {
          // Keep one refusal behind the other uploads, ahead of a question.
          const later = state.outbox.filter((p) => p.replyTo === part.replyTo);
          const existing = later.find((p) => p.missing);
          if (existing?.missing) existing.missing.push(...notice.missing);
          else {
            const last = later.findLast((p) => p.file);
            if (last?.used) {
              notice.used = last.used;
              delete last.used;
            }
            state.outbox.splice(
              last ? state.outbox.indexOf(last) + 1 : index,
              0,
              notice,
            );
          }
        } else if (notice) state.outbox.splice(index, 0, notice);
        const open = openQuestion(state, part.thread);
        if (part.question && open?.ref === part.ref) {
          if (sent) open.sent = sent;
          else cancelQuestions(state, part.thread);
        }
      });
      if (part.question) ring("work");
      if (part.file) await remove(part.file);
    }
  }

  // stream -------------------------------------------------------------------

  // A rename also sends ready. Only ids can change the binding.
  async function bind(row: {
    agent?: { id?: string };
    person?: { id?: string; language?: string; telegram?: string };
    files?: number;
    sets?: number;
    events?: number;
    live?: number;
    approvals?: number;
    prompts?: number;
    question?: number;
    used?: number;
    sessions?: number;
    projects?: number;
    work?: number;
    workEvents?: number;
    workFiles?: number;
    workQuestions?: number;
    workStopCard?: number;
    workAdd?: number;
    workTalk?: number;
    workJobs?: number;
    workDrafts?: number;
    linkId?: string | null;
  }) {
    const old = data.scope;
    const personId = row.person?.id;
    const agentId = row.agent?.id;
    // A server with storage switched off still identifies both parties and
    // accepts refusals on files/text. An older server supplies neither id.
    const capable = workspace && (row.files === 1 || row.linkId !== undefined);
    if (
      (capable &&
        (typeof personId !== "string" ||
          !personId ||
          typeof agentId !== "string" ||
          !agentId)) ||
      (old &&
        ((personId && personId !== old.personId) ||
          (agentId && agentId !== old.agentId)))
    )
      throw wrongProfile();
    const next =
      capable && typeof row.linkId === "string" && row.linkId
        ? row.linkId
        : undefined;
    const scope: LineScope | undefined =
      capable && personId && agentId && streamProfile
        ? { server: streamProfile.url, personId, agentId, linkId: next ?? null }
        : old && { ...old, linkId: null, questions: undefined };
    const changed = old && old.linkId !== (next ?? null);
    const keep = (id?: string) => !!old && !!next && id === next;
    const dropped = data.queue.filter(
      (m) =>
        (hasFiles(m) || m.linkId !== undefined) &&
        (m.from !== "telegram" || !keep(m.linkId)),
    );
    const staleParts = data.outbox.filter(
      (p) =>
        (p.linkId !== undefined || p.file || p.scopedText !== undefined) &&
        !keep(p.linkId),
    );
    if (changed) {
      link.abort();
      link = new AbortController();
      for (const run of running.values()) {
        if (run.messages.some((message) => dropped.includes(message))) {
          run.abort.abort();
          ended(run);
        }
      }
    }
    enabled = !!workspace && row.files === 1;
    const chat = row.person?.telegram;
    telegram =
      next &&
      row.events === 1 &&
      options.inbox !== false &&
      typeof chat === "string" &&
      /^[1-9]\d{0,19}$/.test(chat)
        ? chat
        : undefined;
    promptsEnabled = row.events === 1 && row.prompts === 1;
    live = row.events === 1 && row.live === 1;
    approvals.connected(
      !!options.approvals && row.events === 1 && row.approvals === 1,
    );
    sets = !!workspace && row.events === 1 && row.sets === 1;
    projectsEnabled = row.projects === 1;
    sessionsEnabled = !!sessions && row.events === 1 && row.sessions === 1;
    usageEnabled = !!workspace && row.events === 1 && row.used === 1;
    questionsEnabled = !!workspace && row.events === 1 && row.question === 1;
    linkId = next;
    drafts?.ready(
      row.events === 1 && row.work === 1 && row.workDrafts === 1
        ? next
        : undefined,
    );
    const language = row.person?.language;
    if (
      changed ||
      (!old && scope) ||
      dropped.length ||
      staleParts.length ||
      (isLanguage(language) && language !== data.language)
    ) {
      await store.change((state) => {
        if (changed) {
          state.session = newSession();
          state.sessions = {};
          state.library = {};
          delete state.projectRefs;
          sessions?.clear();
        }
        if (isLanguage(language)) state.language = language;
        if (!changed && scope && old?.questions)
          scope.questions = old.questions;
        state.scope = scope;
        state.queue = state.queue.filter((m) => !dropped.includes(m));
        state.done.push(...dropped.map((m) => m.id));
        state.outbox = state.outbox.filter((p) => !staleParts.includes(p));
      });
      for (const part of staleParts) if (part.file) await remove(part.file);
      if (dropped.length)
        toConfirm = data.queue.findLast((m) => !m.confirmed)?.id;
    }
    if (workspace && row.events === 1) {
      events ??= openEvents();
      events.now();
    } else {
      events?.close();
      events = undefined;
    }
    if (!ready) readyAt = performance.now();
    ready = true;
    schedules = sets && row.work === 1 && row.workJobs === 1 && !!linkId;
    groups?.ready(
      row.events === 1 && row.work === 1,
      row.workEvents === 1,
      row.files === 1 && row.workFiles === 1,
      row.workQuestions === 1,
      row.workJobs === 1,
      promptsEnabled,
      row.workStopCard === 1,
      row.workAdd === 1,
      row.workTalk === 1,
    );
    ring("confirm");
    ring("work");
    ring("send");
  }

  // finish takes the messages out of the queue synchronously, before its
  // first await. A Stop during that write cannot claim the same run again.
  const active = (run?: Run) =>
    run && data.queue.includes(run.messages[0]) ? run : undefined;

  async function stopRun(id: string) {
    if (!events) return;
    const run = active(Array.from(running.values()).find((r) => r.id === id));
    if (run) {
      run.abort.abort();
      await finish(run.messages, own("listener.stopped"), {
        parent: run.parent,
        usage: run.usage,
        unsafe: run.scoped,
        privateReply: run.privateReply,
        markdown: run.said.join("\n\n"),
      });
      ended(run);
    }
    events.now();
  }

  async function take(message: LineMessage) {
    if (store.knows(message.id)) {
      // The confirmation was lost on the way.
      toConfirm = message.id;
      return ring("confirm");
    }
    if (
      (hasFiles(message) || message.linkId !== undefined) &&
      (!linkId || message.from !== "telegram" || message.linkId !== linkId)
    ) {
      await store.change((state) => {
        state.done.push(message.id);
      });
    } else if (
      !hasFiles(message) &&
      !message.pick &&
      lineCommandIn(message.text) === "stop" &&
      (!isOld(message) || openQuestion(data, message.thread))
    ) {
      const current = active(running.get(message.thread ?? ""));
      current?.abort.abort();
      // All that waits came before this. A /new among it still counts.
      const waiting = data.queue.filter(
        (m) =>
          m.thread === message.thread &&
          !current?.messages.includes(m) &&
          (hasFiles(m) || m.pick || lineCommandIn(m.text) !== "new"),
      );
      const said =
        waiting.length || openQuestion(data, message.thread)
          ? current || waiting.some((m) => m.runs)
            ? "listener.stoppedAll"
            : "listener.stoppedWaiting"
          : current
            ? "listener.stopped"
            : "listener.nothingRuns";
      await store.change((state) => {
        cancelQuestions(state, message.thread);
        const ids = [
          ...(current?.messages.map((m) => m.id) ?? []),
          ...waiting.map((m) => m.id),
          message.id,
        ];
        state.queue = state.queue.filter((m) => !ids.includes(m.id));
        state.done.push(...ids);
        if (events && current?.said.length) {
          state.outbox.push(
            ...parts(
              current.parent,
              "",
              current.scoped,
              current.said.join("\n\n"),
              current.privateReply,
            ),
          );
        }
        const notice = parts(message, own(said));
        if (current?.usage && message.from === "telegram" && message.linkId)
          notice[notice.length - 1].used = current.usage.read();
        state.outbox.push(...notice);
      });
      if (current) ended(current);
      ring("send");
    } else
      await store.change((state) => {
        // Only the private queue can supply a saved inbox identity.
        if (Array.isArray(message.files))
          for (const file of message.files) if (file) delete file.kept;
        state.queue.push({ ...message, confirmed: false, runs: 0 });
      });
    toConfirm = message.id;
    ring("confirm");
  }

  const status = (more: object) =>
    saveJson(join(options.home, "status.json"), {
      pid: process.pid,
      program: agent.name,
      ...more,
    }).catch(() => undefined);

  const recentAsks = new Map<string, number>();
  async function answerAsk(request: ListenerAsk, connection: AbortSignal) {
    if (
      !sessionsEnabled ||
      !sessions ||
      !linkId ||
      !events ||
      connection.aborted
    )
      return;
    const now = Date.now();
    for (const [id, until] of recentAsks)
      if (until <= now) recentAsks.delete(id);
    if (recentAsks.has(request.ask) || recentAsks.size >= 512) return;
    recentAsks.set(request.ask, now + 30_000);
    const reply = await sessions.ask(request).catch(async () => {
      // A failed durable save still ends the listener.
      await store.saved();
      return { ok: false, reason: "failed" };
    });
    const body = {
      kind: "reply",
      instance: data.instance,
      ask: request.ask,
      ...reply,
    };
    const stop = AbortSignal.any([
      signal,
      link.signal,
      connection,
      AbortSignal.timeout(10_000),
    ]);
    // State and replies share the server's ten events per second. Retry
    // only an explicit rate refusal, without repeating the local action.
    void sendReply(body, stop).catch(() => undefined);
  }

  async function sendReply(body: object, stop: AbortSignal) {
    while (!stop.aborted) {
      try {
        await lineJson(await post("event", body, stop));
        return;
      } catch (error) {
        if (!(error instanceof Refused) || error.reason !== "slow_down") return;
        await sleep(1000, undefined, { signal: stop });
      }
    }
  }

  async function streamLoop() {
    let failures = 0;
    let first = true;
    while (!signal.aborted) {
      const connection = new AbortController();
      // By the clock on the wall: a timer stands still while the computer
      // sleeps, and the connection is dead when it wakes up.
      let heard = Date.now();
      const watchdog = setInterval(() => {
        if (Date.now() - heard > timings.silent) connection.abort();
      }, timings.check);
      let taking: Promise<void> = Promise.resolve();
      let why = "";
      let since: number | undefined;
      try {
        const query = new URLSearchParams({ instance: data.instance });
        if (workspace) {
          query.set("files", "1");
          query.set("events", "1");
          query.set("threads", "1");
          query.set("live", "1");
          query.set("prompts", "1");
          if (options.approvals) query.set("approvals", "1");
          if (groups) {
            query.set("work", "1");
            query.set("workEvents", "1");
            query.set("workFiles", "1");
            query.set("workQuestions", "1");
            query.set("workStopCard", "1");
            query.set("workJobs", "1");
            query.set("workTalk", "1");
            if (options.followUps !== false) query.set("workAdd", "1");
            if (drafts) query.set("workDrafts", "1");
          }
        }
        // This listener knows Russian; an older one is told English.
        query.set("ru", "1");
        if (options.take && first) query.set("take", "1");
        const response = await call(
          `stream?${query}`,
          {
            headers: { accept: "text/event-stream" },
            signal: AbortSignal.any([signal, connection.signal]),
          },
          2_000_000_000,
        );
        if (!response.body)
          throw new NetworkError("Zack returned an empty event stream.");
        const feed = sseFrames((frame) => {
          if (frame.event === "replaced") return fail(finals.replaced());
          if (
            frame.event === "workStop" ||
            frame.event === "workNew" ||
            frame.event === "workLinks"
          ) {
            if (since && groups) {
              taking = taking.then(() => {
                if (frame.event === "workStop" && drafts?.stop(frame.data))
                  return;
                return groups.control(frame.event, frame.data);
              });
              taking.catch(fail);
            }
            return;
          }
          if (frame.event === "work") {
            if (since && groups) {
              taking = taking.then(() => {
                if (!drafts?.take(frame.data)) return groups.take(frame.data);
              });
              taking.catch(fail);
            }
            return;
          }
          if (frame.event === "event") {
            if (!since || !workspace) return;
            const row = JSON.parse(frame.data);
            if (row?.kind === "stop" && typeof row.run === "string") {
              taking = taking.then(() => stopRun(row.run));
              taking.catch(fail);
            } else if (row?.kind === "approve") {
              taking = taking.then(() => approvals.answer(row));
              taking.catch(fail);
            } else if (row?.kind === "ask") {
              const ask = listenerAsk.safeParse(row);
              if (ask.success) {
                taking = taking.then(() =>
                  answerAsk(ask.data, connection.signal),
                );
                taking.catch(fail);
              }
            }
            return;
          }
          if (frame.event !== "ready" && frame.event !== "message") return;
          const row = JSON.parse(frame.data);
          if (frame.event === "ready") {
            if (streamProfile)
              void rememberHandle(streamProfile, row.agent?.handle);
            log(
              `${since ? "renamed" : first ? "listening" : "connected again"}${row.linked === false ? ". No Telegram is connected yet: your person does that in Zack" : ""}`,
            );
            first = false;
            taking = taking.then(() => bind(row));
            taking.catch(fail);
            failures = 0;
            since ??= Date.now();
            void status({
              connected: true,
              since: new Date(since).toISOString(),
              agent: row.agent?.handle,
              person: row.person?.handle,
              linked: row.linked,
            });
            return;
          }
          if (
            !since ||
            typeof row.id !== "string" ||
            typeof row.text !== "string"
          )
            return;
          const message: LineMessage = {
            id: row.id,
            text: row.text,
            at: String(row.at),
            from: row.from,
            ...(row.live === true && { live: true }),
            ...(row.chat === "private" && { chat: "private" }),
            ...(row.from === "telegram" && {
              model: modelName.safeParse(row.model).data,
              effort: effortName.safeParse(row.effort).data,
            }),
            ...(row.pick === true && { pick: true }),
            thread: row.thread ?? undefined,
            linkId: row.linkId ?? undefined,
            files: row.files,
            expiresAt: row.expiresAt,
            fileError: row.fileError,
            replyTo:
              typeof row.replyTo?.text === "string"
                ? { id: String(row.replyTo.id), text: row.replyTo.text }
                : null,
          };
          // In order; a disk that cannot store ends the listener.
          taking = taking.then(() => {
            if (
              promptsEnabled &&
              privateChat(message) &&
              message.thread &&
              typeof row.excerpt === "string" &&
              row.excerpt.length <= 1024
            )
              message.excerpt = row.excerpt;
            if (
              promptsEnabled &&
              privateChat(message) &&
              agent.ownSetup &&
              agent.name === "Claude Code" &&
              row.ownCommand === true
            )
              message.ownCommand = true;
            if (promptsEnabled && privateChat(message) && row.fileText === true)
              message.fileText = true;
            return take(message);
          });
          taking.catch(fail);
        });
        const reader = response.body
          .pipeThrough(new TextDecoderStream())
          .getReader();
        try {
          for (;;) {
            const { done, value } = await reader.read();
            if (done) break;
            heard = Date.now();
            feed(value);
          }
        } finally {
          await reader.cancel().catch(() => undefined);
        }
      } catch (error) {
        if (!signal.aborted && error instanceof Refused)
          log(`Zack refused the connection${reasonForLog(error.reason)}`);
        if (error instanceof NetworkError) why = ` ${error.message}`;
      } finally {
        connection.abort();
        clearInterval(watchdog);
        await taking.catch(() => undefined);
        connectedMs = connectedTime();
        ready = false;
        drafts?.ready();
        groups?.ready(false);
        events?.close();
        events = undefined;
      }
      if (signal.aborted) break;
      // At once after a good connection: its sign-in ran out, or Zack restarts.
      if (since && Date.now() - since >= timings.steady) continue;
      failures += 1;
      const wait = backoff(failures);
      if (failures === 1 || failures % 10 === 0)
        log(
          `connection lost, trying again in ${Math.ceil(wait / 1000)} s.${why}`,
        );
      if (failures === 1) void status({ connected: false });
      await pause(wait);
    }
  }

  const loops = [streamLoop, confirmLoop, workLoop, sendLoop].map((loop) =>
    loop().catch(fail),
  );
  if (options.chores)
    loops.push(
      runChores(
        options.chores,
        credentialsForRequest,
        () => data.queue.length > 0,
        signal,
      ).catch(fail),
    );
  await Promise.all(loops);
  await drafts?.settled();
  await groups?.settled();
  for (const timer of timers.values()) clearTimeout(timer);
  await status({ connected: false });
  if (fatal) throw fatal;
}
