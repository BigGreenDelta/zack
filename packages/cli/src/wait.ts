import { createHash } from "node:crypto";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import type { OpOutput } from "@zack/core";
import {
  type Credentials,
  directory,
  fetchApi,
  NetworkError,
  profile,
  readJson,
  responseData,
  saveJson,
} from "./client.ts";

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
