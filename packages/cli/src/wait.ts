import { createHash } from "node:crypto";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import type { OpOutput } from "@zack/core";
import {
  type Credentials,
  directory,
  fetchApi,
  invoke,
  NetworkError,
  profile,
  RemoteError,
  readJson,
  responseData,
  saveJson,
} from "./client.ts";

import { streamEvents } from "./local.ts";

export async function waitForAgent(
  credentials: Credentials,
  since: string,
  signal: AbortSignal,
  print: (page: OpOutput<"agent.wait">) => void,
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
  const cursor =
    since === "last" ? ((await readJson(path))?.cursor ?? 0) : Number(since);
  let retry = 500;
  while (!signal.aborted) {
    try {
      const response = await fetchApi(
        credentials.url,
        "/api/v1/op/agent.wait",
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ since: cursor, seconds: 12 }),
          signal,
        },
        credentials.token,
      );
      const page = await responseData<OpOutput<"agent.wait">>(response);
      if (page.events.length) {
        print(page);
        await saveJson(path, { cursor: page.cursor });
        return;
      }
      retry = 500;
    } catch (error) {
      if (signal.aborted) return;
      if (!(error instanceof NetworkError)) throw error;
      await delay(retry, undefined, { signal }).catch(() => undefined);
      retry = Math.min(10000, retry * 2);
    }
  }
}

/** The stream carries invalidations only. Re-read the authorized result on open,
 * matching events, deadline and reconnect, including updates from other servers. */
export async function waitForAnswer(
  credentials: Credentials,
  kind: "task" | "request",
  id: string,
  signal: AbortSignal,
) {
  while (!signal.aborted) {
    const controller = new AbortController();
    const combined = AbortSignal.any([signal, controller.signal]);
    let revision = 0;
    let changed = () => {};
    let subject = id;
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
          })) as OpOutput<"request.wait">;
          if (
            row.state !== "pending" ||
            row.status === "rejected" ||
            row.status === "canceled"
          )
            return {
              id,
              status: row.status,
              answer: row.selections ?? row.answer ?? row.question.fallback,
              evidence: row.evidence,
              credentialRef: row.credentialRef,
            };
          remaining = Math.max(50, Date.parse(row.deadline) - Date.now());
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
