import {
  createZackClient,
  type Zack,
  ZackRequestError,
} from "../../packages/client/src/index.ts";
import { fileTransferMs } from "../../packages/core/src/file-limit.ts";

/** Everything the tool uses of Zack: its public operations and its files. */
export type Remote = {
  zack: Zack;
  upload(name: string, type: string, data: Uint8Array): Promise<string>;
  download(id: string): Promise<{ name: string; data: Uint8Array }>;
};

export const errorCode = (error: unknown) =>
  (error as { code?: string } | undefined)?.code;

export function connect(url: string, token: string): Remote {
  const origin = url.replace(/\/+$/, "");
  const send = async (path: string, init: RequestInit, timeout = 120_000) => {
    const response = await fetch(`${origin}${path}`, {
      ...init,
      headers: { ...init.headers, authorization: `Bearer ${token}` },
      redirect: "error",
      signal: AbortSignal.timeout(timeout),
    });
    if (response.ok) return response;
    const { error } = await response.json().catch(() => ({ error: undefined }));
    throw new ZackRequestError(
      error?.message ?? `Zack returned HTTP ${response.status}.`,
      error?.code,
      error?.hint,
    );
  };
  return {
    zack: createZackClient(async (path, input) => {
      const response = await send(path, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(input),
      });
      return (await response.json()).data;
    }),
    async upload(name, type, data) {
      const body = new FormData();
      body.set("file", new File([new Uint8Array(data)], name, { type }));
      const response = await send(
        "/api/v1/files",
        { method: "POST", body },
        fileTransferMs,
      );
      return (await response.json()).data.id;
    },
    async download(id) {
      const response = await send(`/api/v1/files/${id}`, {}, fileTransferMs);
      const name = /filename\*=UTF-8''(\S+)/.exec(
        response.headers.get("content-disposition") ?? "",
      )?.[1];
      return {
        name: name ? decodeURIComponent(name) : id,
        data: new Uint8Array(await response.arrayBuffer()),
      };
    },
  };
}

/** Runs work on every item, a few at a time, in order of start. */
export async function each<T>(
  items: Iterable<T>,
  size: number,
  work: (item: T) => Promise<void>,
) {
  const queue = [...items][Symbol.iterator]();
  await Promise.all(
    Array.from({ length: size }, async () => {
      for (const item of queue) await work(item);
    }),
  );
}
