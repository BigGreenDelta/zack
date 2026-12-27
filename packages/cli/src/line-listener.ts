import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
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
import { AgentFailed, type LineAgent } from "./line-agents.ts";
import { type ChoreProgram, runChores } from "./line-chores.ts";
import type { LineMessage, LineStore, Part, Queued } from "./line-state.ts";
import {
  cutOffNote,
  lineCommandIn,
  oldPrompt,
  pieceLength,
  plainPrompt,
  splitAnswer,
} from "./line-text.ts";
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
  /** Time for further old messages, or the rest of a long text, to arrive. */
  gather: 1_000,
  /** The pieces of one text reach Zack at most this far apart. */
  apart: 2_000,
};

export type LineOptions = {
  store: LineStore;
  home: string;
  agent: LineAgent;
  chores?: ChoreProgram;
  minutes: number;
  take?: boolean;
  credentials: () => Promise<Credentials | null>;
  /** After a refused sign-in: is it still worth using? */
  recheck: (token: string) => Promise<boolean>;
  signal: AbortSignal;
  log: (line: string) => void;
  timings?: Partial<typeof lineTimings>;
};

/** The door said no. Its `reason` decides, not its text. */
class Refused extends Error {
  constructor(
    readonly reason: string,
    message: string,
  ) {
    super(message);
  }
}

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

async function refusal(response: Response): Promise<Error> {
  const body = await response.json().catch(() => null);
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
  return new Refused(reason, String(error?.message ?? "Refused."));
}

type Waiter = { promise: Promise<void>; wake: () => void };
const waiter = (): Waiter => {
  const { promise, resolve } = Promise.withResolvers<void>();
  return { promise, wake: resolve };
};

/**
 * Listens for the messages of this agent's person, has the agent answer them
 * one after the other, and sends the answers. Four loops share the store:
 *
 *   stream   message -> disk            (`/stop` acts here, at once)
 *   confirm  tells Zack that it is on disk
 *   work     runs the oldest message; its answer goes to disk
 *   send     disk -> Zack
 *
 * Every step is on disk before the next one, so each can be repeated: Zack
 * knows a message by its id and an answer by its `ref`.
 */
export async function runLine(options: LineOptions) {
  const { store, agent, log } = options;
  const { data } = store;
  const timings = { ...lineTimings, ...options.timings };
  const ending = new AbortController();
  const signal = AbortSignal.any([options.signal, ending.signal]);
  let fatal: Error | undefined;
  const fail = (error: Error) => {
    fatal ??= error;
    ending.abort();
  };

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
      const credentials = await credentialsForRequest();
      if (!credentials) throw finals.sign_in();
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
      const final = finals[error.reason]?.();
      if (final) fail(final);
      throw error;
    }
  }
  const post = (path: string, body: unknown) =>
    call(path, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
      signal,
    });

  // confirm ------------------------------------------------------------------

  /** The newest message on disk that Zack does not know about yet. */
  let toConfirm = data.queue.findLast((m) => !m.confirmed)?.id;
  async function confirmLoop() {
    let failures = 0;
    while (!signal.aborted) {
      const id = toConfirm;
      if (!id) {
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
        log(`could not confirm a message (${error.reason})`);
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

  let current: { ids: string[]; abort: AbortController } | undefined;
  const parts = (ids: string[], answer: string): Part[] => {
    const id = ids[ids.length - 1];
    return splitAnswer(answer).map((text, index) => ({
      ref: `${id}.${index + 1}`,
      text,
      replyTo: id,
    }));
  };
  /** The messages are answered: their text leaves the disk with this. */
  const finish = async (ids: string[], answer: string) => {
    await store.change((state) => {
      state.queue = state.queue.filter((m) => !ids.includes(m.id));
      state.done.push(...ids);
      state.outbox.push(...parts(ids, answer));
    });
    ring("send");
  };
  const own = (key: PlainKey) => t(data.language, key);
  const isOld = (message: LineMessage) =>
    Date.now() - Date.parse(message.at) > day;

  async function answer(messages: Queued[], prompt: string) {
    const ids = messages.map((m) => m.id);
    const abort = new AbortController();
    current = { ids, abort };
    const limit = AbortSignal.timeout(options.minutes * 60_000);
    const started = Date.now();
    let text: string;
    try {
      await store.change(() => {
        for (const message of messages) message.runs += 1;
      });
      text = await agent.run({
        prompt,
        session: { ...data.session },
        onSession: (id) =>
          store.change((state) => {
            state.session = { id, started: true };
          }),
        signal: AbortSignal.any([signal, abort.signal, limit]),
        env: {
          ZACK_LINE_SESSION: data.session.id,
          ZACK_LINE_MESSAGE: ids[ids.length - 1],
        },
      });
      if (!text.trim()) text = own("listener.noWords");
      log(
        `answered after ${Math.round((Date.now() - started) / 1000)} s, ${text.length} characters`,
      );
    } catch (error) {
      // Stopped by the person: that has its own answer. Ended by a stop of
      // the listener: the message stays and is taken up again at the start.
      if (abort.signal.aborted || signal.aborted) return;
      if (limit.aborted) {
        text = t(data.language, "listener.tooLong", {
          minutes: options.minutes,
        });
        log(`stopped after ${options.minutes} minutes`);
      } else if (error instanceof AgentFailed) {
        text = own(error.sentence);
        log(`failed: ${error.detail}`);
      } else {
        text = own("listener.notStarted");
        log(`failed: ${error instanceof Error ? error.message : error}`);
      }
    } finally {
      current = undefined;
    }
    if (!abort.signal.aborted) await finish(ids, text);
  }

  /** The rest of a long text that was cut on its way here, waited for. */
  async function withPieces(head: Queued) {
    const pieces = [head];
    if (head.text.length <= pieceLength) return pieces;
    for (let seen = 0; seen !== data.queue.length && !signal.aborted; ) {
      seen = data.queue.length;
      await pause(timings.gather);
    }
    for (const next of data.queue.slice(1)) {
      const gap =
        Date.parse(next.at) - Date.parse(pieces[pieces.length - 1].at);
      if (
        !next.confirmed ||
        lineCommandIn(next.text) ||
        gap > timings.apart ||
        (next.replyTo && next.replyTo.id !== head.replyTo?.id)
      )
        break;
      pieces.push(next);
    }
    return pieces;
  }

  async function workLoop() {
    while (!signal.aborted) {
      const [head] = data.queue;
      if (!head?.confirmed) {
        await bells.work.promise;
        continue;
      }
      const command = lineCommandIn(head.text);
      if (isOld(head)) {
        await pause(timings.gather);
        if (signal.aborted) return;
        const next = data.queue.findIndex((m) => !m.confirmed || !isOld(m));
        const old = data.queue.slice(0, next < 0 ? undefined : next);
        const asked = old.filter((m) => !lineCommandIn(m.text));
        const spent = asked.filter((m) => m.runs >= 3);
        if (spent.length)
          await finish(
            spent.map((m) => m.id),
            own("listener.cutOff"),
          );
        else if (asked.length) await answer(old, oldPrompt(asked));
        else
          await store.change((state) => {
            state.queue = state.queue.filter((m) => !old.includes(m));
            state.done.push(...old.map((m) => m.id));
          });
      } else if (command === "new") {
        await store.freshSession();
        await finish([head.id], own("listener.newConversation"));
      } else {
        const pieces = await withPieces(head);
        // Stopped, by the person or the computer, while this waited.
        if (signal.aborted || data.queue[0] !== head) continue;
        if (head.runs >= 3) {
          await finish(
            pieces.map((m) => m.id),
            own("listener.cutOff"),
          );
          continue;
        }
        const text = pieces.map((m) => m.text).join("\n");
        const prompt = plainPrompt({ ...head, text });
        await answer(pieces, head.runs ? `${cutOffNote}\n\n${prompt}` : prompt);
      }
    }
  }

  // send ---------------------------------------------------------------------

  async function sendLoop() {
    let failures = 0;
    while (!signal.aborted) {
      const [part] = data.outbox;
      if (!part) {
        await bells.send.promise;
        continue;
      }
      try {
        await post("answer", part);
      } catch (error) {
        if (signal.aborted) return;
        if (!(error instanceof Refused)) {
          failures += 1;
          held("send an answer", failures, error);
          await pause(backoff(failures));
          continue;
        }
        if (error.reason === "slow_down") {
          await pause(timings.slowDown);
          continue;
        }
        if (part.replyTo) {
          // The message it answers may be gone; the answer still counts.
          await store.change(() => {
            part.replyTo = undefined;
          });
          continue;
        }
        log(`Zack refused a part of an answer (${error.reason})`);
      }
      failures = 0;
      await store.change((state) => {
        state.outbox = state.outbox.filter((p) => p !== part);
      });
    }
  }

  // stream -------------------------------------------------------------------

  async function take(message: LineMessage) {
    if (store.knows(message.id)) {
      // The confirmation was lost on the way.
      toConfirm = message.id;
      return ring("confirm");
    }
    if (lineCommandIn(message.text) === "stop" && !isOld(message)) {
      const running = current;
      running?.abort.abort();
      // All that waits came before this. A /new among it still counts.
      const waiting = data.queue.filter(
        (m) => !running?.ids.includes(m.id) && lineCommandIn(m.text) !== "new",
      );
      const said = waiting.length
        ? running || waiting.some((m) => m.runs)
          ? "listener.stoppedAll"
          : "listener.stoppedWaiting"
        : running
          ? "listener.stopped"
          : "listener.nothingRuns";
      await store.change((state) => {
        const ids = [
          ...(running?.ids ?? []),
          ...waiting.map((m) => m.id),
          message.id,
        ];
        state.queue = state.queue.filter((m) => !ids.includes(m.id));
        state.done.push(...ids);
        state.outbox.push(...parts([message.id], own(said)));
      });
      ring("send");
    } else
      await store.change((state) => {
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
          if (frame.event !== "ready" && frame.event !== "message") return;
          const row = JSON.parse(frame.data);
          if (frame.event === "ready") {
            if (streamProfile)
              void rememberHandle(streamProfile, row.agent?.handle);
            log(
              `${since ? "renamed" : first ? "listening" : "connected again"} as @${row.agent?.handle} for @${row.person?.handle}${row.linked === false ? ". No Telegram is connected yet: your person does that in Zack" : ""}`,
            );
            first = false;
            const language = row.person?.language;
            if (isLanguage(language) && language !== data.language) {
              taking = taking.then(() =>
                store.change((state) => {
                  state.language = language;
                }),
              );
              taking.catch(fail);
            }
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
          if (typeof row.id !== "string" || typeof row.text !== "string")
            return;
          const message: LineMessage = {
            id: row.id,
            text: row.text,
            at: String(row.at),
            replyTo:
              typeof row.replyTo?.text === "string"
                ? { id: String(row.replyTo.id), text: row.replyTo.text }
                : null,
          };
          // In order; a disk that cannot store ends the listener.
          taking = taking.then(() => take(message));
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
          log(`Zack refused the connection (${error.reason})`);
        if (error instanceof NetworkError) why = ` ${error.message}`;
      } finally {
        clearInterval(watchdog);
        await taking.catch(() => undefined);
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
  await status({ connected: false });
  if (fatal) throw fatal;
}
