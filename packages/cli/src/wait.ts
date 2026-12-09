import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as delay } from "node:timers/promises";
import type { OpOutput } from "@zack/core";
import {
  type Credentials,
  directory,
  fetchApi,
  invoke,
  localSessionId,
  NetworkError,
  profile,
  RemoteError,
  readJson,
  responseData,
  saveJson,
} from "./client.ts";

import { Usage } from "./commands.ts";
import { mkdir } from "./home-fs.ts";
import { streamEvents } from "./local.ts";
import { signalReference } from "./session-wake.ts";

/** Start one turn in an explicitly named local session. The executable and flags
 * are fixed. Only the addressed result is passed to the resumed harness. */
export function focusedWaitCommand(
  family: string,
  args: string[],
): {
  family: "request" | "task";
  id: string;
  since?: number;
  resume: ReturnType<typeof sessionResume>;
} | null {
  if (
    (family !== "request" && family !== "task") ||
    !args.includes("--until-answered")
  )
    return null;
  const localArgs = args.filter((arg) => arg !== "--json");
  const resume = sessionResume(localArgs);
  const cursorFlag = localArgs.indexOf("--since");
  let since: number | undefined;
  if (cursorFlag >= 0) {
    const [, cursor] = localArgs.splice(cursorFlag, 2);
    since = Number(cursor);
    if (
      family !== "request" ||
      !/^\d+$/.test(cursor ?? "") ||
      !Number.isSafeInteger(since)
    )
      throw new Usage("Use --since with a request follow-up cursor.");
  }
  const [action, id, flag] = localArgs;
  if (
    localArgs.length !== 3 ||
    flag !== "--until-answered" ||
    !id ||
    (action !== "wait" && !(family === "task" && action === "answer"))
  )
    throw new Usage(
      "Use zack request wait <id> --until-answered or zack task wait <number> --until-answered.",
    );
  return { family, id, since, resume };
}

export function sessionResume(args: string[]) {
  const pos = args.indexOf("--resume");
  if (pos < 0) return undefined;
  const [harness, id] = args.splice(pos, 3).slice(1);
  if (
    !id ||
    !(
      harness === "t3"
        ? /^[A-Za-z0-9][A-Za-z0-9:_-]{0,255}$/
        : /^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/
    ).test(id) ||
    !["codex", "cursor", "claude", "gemini", "t3"].includes(harness)
  )
    throw new Usage("Use --resume claude|codex|cursor|gemini|t3 SESSION_ID.");
  const resume = async (
    result: {
      events: {
        cursor: number;
        kind: string;
        task?: string | number | null;
        request?: string | null;
        requestId?: string | null;
        actorId?: string | null;
        sender?: string | null;
      }[];
    },
    signal: AbortSignal,
  ) => {
    const details = JSON.stringify(result);
    const data =
      Buffer.byteLength(details) <= 16_384
        ? details
        : JSON.stringify(
            result.events.map((event) => ({
              cursor: event.cursor,
              kind: event.kind,
              task: event.task,
              request: event.request ?? event.requestId,
              sender: event.sender ?? event.actorId ?? "system or unknown",
            })),
          );
    const prompt = `${signalReference}\n${data}`;
    const command = harness === "cursor" ? "agent" : harness;
    const argv =
      harness === "codex"
        ? ["exec", "resume", id, "-"]
        : harness === "t3"
          ? ["thread", "send", id, "-"]
          : harness === "claude"
            ? ["--resume", id, "-p"]
            : harness === "gemini"
              ? ["--resume", id, "--prompt", "Read the Zack update from stdin."]
              : ["--resume", id, "--print", prompt];
    await new Promise<void>((resolve, reject) => {
      const child = spawn(command, argv, {
        shell: false,
        env: { ...process.env, ZACK_AUTOMATIC_WAKE: "1" },
        stdio: ["pipe", 2, 2],
        signal,
      });
      child.once("error", reject);
      child.stdin?.on("error", (error) => {
        if ((error as NodeJS.ErrnoException).code !== "EPIPE") reject(error);
      });
      child.once("close", (code, reason) =>
        code === 0
          ? resolve()
          : reject(
              new Error(
                `${harness} could not resume session ${id} (${reason ?? code}).`,
              ),
            ),
      );
      child.stdin?.end(harness === "cursor" ? undefined : prompt);
    });
  };
  return Object.assign(resume, { session: id, harness });
}

type AgentPage = Extract<OpOutput<"request.wait">, { events: unknown[] }>;
type Delivery = AgentPage & { batchId: string };

async function registeredSession(
  credentials: Credentials,
  explicitSession?: string,
) {
  const sessionId = explicitSession ?? localSessionId();
  const sessions = sessionId
    ? ((await invoke(credentials, "session.list", {}).catch((error) => {
        if (error instanceof RemoteError && error.code === "not_found")
          return undefined;
        throw error;
      })) as OpOutput<"session.list"> | undefined)
    : undefined;
  return sessions?.find(
    (row) => row.session === sessionId || row.thread === sessionId,
  );
}

async function deliverWaitBatch(
  credentials: Credentials,
  batch: string,
  send: () => void | Promise<void>,
) {
  const receipt = async (status: "handed" | "delivered" | "uncertain") =>
    (await invoke(credentials, "session.receipt", {
      batch,
      status,
    })) as OpOutput<"session.receipt">;
  if (!(await receipt("handed")).accepted) return false;
  try {
    await send();
    await receipt("delivered");
  } catch (error) {
    // A listener can have printed the data before its requested resume failed.
    await receipt("uncertain").catch(() => undefined);
    throw error;
  }
  return true;
}

export async function forwardFocusedAnswer(
  credentials: Credentials,
  focused: NonNullable<ReturnType<typeof focusedWaitCommand>>,
  result: NonNullable<Awaited<ReturnType<typeof waitForAnswer>>>,
  signal: AbortSignal,
  print: (
    events: OpOutput<"session.receive">["events"],
    complete: boolean,
  ) => void,
) {
  const target = await registeredSession(credentials, focused.resume?.session);
  const followUps =
    "followUps" in result && !("answer" in result)
      ? result.followUps
      : undefined;
  const batch = (await invoke(credentials, "session.receive", {
    session: target?.id,
    mode: "wait",
    [focused.family]: focused.id,
    focus:
      focused.family === "task"
        ? "answer" in result && result.answer
          ? "task-answer"
          : "task-end"
        : followUps?.length
          ? "follow-up"
          : "outcome",
    cursors:
      "answerCursor" in result
        ? result.answerCursor
          ? [result.answerCursor]
          : []
        : followUps?.map((item) => item.cursor),
  })) as OpOutput<"session.receive">;
  if (!batch.id) return;
  const complete =
    !followUps ||
    followUps.every((item) =>
      batch.events.some((event) => event.cursor === item.cursor),
    );
  await deliverWaitBatch(credentials, batch.id, async () => {
    print(batch.events, complete);
    await focused.resume?.(
      { events: batch.events, ...(complete && { result }) },
      signal,
    );
  });
}

export async function waitForAgent(
  credentials: Credentials,
  since: string,
  signal: AbortSignal,
  print: (page: Delivery) => void | Promise<void>,
  explicitSession?: string,
) {
  const identity = await responseData<{ id: string }>(
    await fetchApi(
      credentials.url,
      "/api/v1/op/me",
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: "{}",
        signal,
      },
      credentials.token,
    ),
  );
  const key = createHash("sha256")
    .update(JSON.stringify([credentials.url, identity.id, profile()]))
    .digest("hex");
  const path = join(directory, `wait-${key}.json`);
  await mkdir(directory, { recursive: true, mode: 0o700 });
  // SQLite's kernel-backed writer lock is released even when the listener is killed.
  const lock = new DatabaseSync(`${path}.lock`);
  try {
    try {
      lock.exec("PRAGMA busy_timeout=0; BEGIN IMMEDIATE");
    } catch (error) {
      if (
        error instanceof Error &&
        /database is locked|database is busy/i.test(error.message)
      )
        throw new Usage("Another zack wait listener is using this checkpoint.");
      throw error;
    }
    const target = await registeredSession(credentials, explicitSession);
    const saved = since === "last" ? await readJson(path) : undefined;
    let cursor = since === "last" ? (saved?.cursor ?? 0) : Number(since);
    const deliver = async (batch: Delivery) => {
      const claim = (await invoke(credentials, "session.receive", {
        session: target?.id,
        mode: "wait",
        cursors: batch.events.map((event) => event.cursor),
      })) as OpOutput<"session.receive">;
      const claimed = new Map(
        claim.events.map((event) => [event.cursor, event]),
      );
      const events = batch.events.flatMap((event) => {
        const receipt = claimed.get(event.cursor);
        return receipt
          ? [
              {
                ...event,
                message: receipt.message,
                sender: receipt.sender,
                possiblySeen: receipt.possiblySeen,
              },
            ]
          : [];
      });
      // A bounded claim may represent only a prefix of the polled page.
      const through = events.at(-1)?.cursor ?? batch.cursor;
      if (events.length && claim.id) {
        const sent = await deliverWaitBatch(credentials, claim.id, () =>
          print({ ...batch, cursor: through, events }),
        );
        if (!sent) return false;
      }
      await saveJson(path, { cursor: through });
      cursor = through;
      return !!events.length;
    };
    if (saved?.pending && (await deliver(saved.pending))) return;

    let retry = 500;
    while (!signal.aborted) {
      try {
        const response = await fetchApi(
          credentials.url,
          "/api/v1/op/request.wait",
          {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ since: cursor, seconds: 12 }),
            signal,
          },
          credentials.token,
        );
        const page =
          await responseData<
            Extract<OpOutput<"request.wait">, { events: unknown[] }>
          >(response);
        if (page.events.length) {
          const batchId =
            page.batchId ??
            createHash("sha256")
              .update(
                JSON.stringify([key, page.events.map((event) => event.cursor)]),
              )
              .digest("hex");
          const batch = { ...page, batchId };
          await saveJson(path, { cursor, pending: batch });
          if (await deliver(batch)) return;
        }
        retry = 500;
      } catch (error) {
        if (signal.aborted) return;
        if (!(error instanceof NetworkError)) throw error;
        await delay(retry, undefined, { signal }).catch(() => undefined);
        retry = Math.min(10000, retry * 2);
      }
    }
  } finally {
    lock.close();
  }
}

/** The stream carries invalidations only. Re-read the authorized result on open,
 * matching events, deadline and reconnect, including updates from other servers. */
export async function waitForAnswer(
  credentials: Credentials,
  kind: "task" | "request",
  id: string,
  signal: AbortSignal,
  since?: number,
) {
  while (!signal.aborted) {
    const controller = new AbortController();
    const combined = AbortSignal.any([signal, controller.signal]);
    let revision = 0;
    let changed = () => {};
    let subject = id;
    let keyReviews = new Set<string>();
    let streamError: unknown;
    const wake = () => {
      revision++;
      changed();
    };
    combined.addEventListener("abort", wake, { once: true });
    const stream = streamEvents(
      credentials,
      combined,
      (event) => {
        if (
          (event.entity === kind && event.id === subject) ||
          keyReviews.has(event.id) ||
          (kind === "task" && event.taskId === subject) ||
          event.op === "sweep"
        )
          wake();
      },
      wake,
    )
      .catch((error) => {
        streamError = error;
      })
      .finally(() => {
        controller.abort();
      });
    try {
      while (!signal.aborted) {
        const before = revision;
        let remaining = 30_000;
        if (kind === "request") {
          const row = (await invoke(credentials, "request.wait", {
            id,
            seconds: 0,
            since,
          })) as Extract<OpOutput<"request.wait">, { id: string }>;
          if ("pending" in row) {
            if (!row.pending.length) return row;
            keyReviews = new Set(
              row.items.flatMap((item) =>
                item.reviewId ? [item.id, item.reviewId] : [item.id],
              ),
            );
            remaining = Math.max(50, Date.parse(row.deadline) - Date.now());
          } else if (
            row.followUp &&
            row.state === "pending" &&
            row.status !== "canceled" &&
            row.status !== "rejected"
          ) {
            return {
              id,
              status: row.status,
              followUp: row.followUp,
              followUps: row.followUps,
            };
          } else if (
            row.state !== "pending" ||
            row.status === "rejected" ||
            row.status === "canceled"
          )
            return {
              id,
              ...(row.question.withdrawal && {
                state: "withdrawn",
                withdrawn: row.question.withdrawal,
              }),
              status: row.status,
              answer:
                row.selections ??
                row.answer ??
                (row.state === "fallback"
                  ? row.question.fallback
                  : row.handoff?.returnedAt
                    ? row.question.blocker
                    : null),
              ...(row.question.generatedCopy?.answer && {
                answerCode: row.question.generatedCopy.answer,
              }),
              answerText: row.answerText,

              verdict: row.verdict,
              evidence: row.evidence,
              credentialRef: row.credentialRef,
            };
          else remaining = Math.max(50, Date.parse(row.deadline) - Date.now());
        } else {
          const row = (await invoke(credentials, "task.get", {
            id,
          })) as OpOutput<"task.get">;
          subject = row.id;
          if (
            row.answer ||
            !row.options?.length ||
            row.status === "done" ||
            row.status === "trash"
          )
            return {
              id: row.num,
              answerCursor: row.answerCursor,
              status: row.answer ? "completed" : "canceled",
              answer: row.selections ?? row.answer,
            };
        }
        if (combined.aborted) break;
        if (before !== revision) continue;
        await new Promise<void>((resolve) => {
          const timer = setTimeout(resolve, Math.min(remaining, 30_000));
          changed = () => {
            clearTimeout(timer);
            resolve();
          };
        });
      }
      if (streamError instanceof RemoteError) throw streamError;
    } catch (error) {
      if (!(error instanceof NetworkError)) throw error;
    } finally {
      controller.abort();
      await stream;
      combined.removeEventListener("abort", wake);
    }
    await delay(500, undefined, { signal }).catch(() => undefined);
  }
}
