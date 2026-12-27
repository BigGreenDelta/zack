import type { PlainKey } from "@zack/i18n";
import { NetworkError } from "./client.ts";
import type { LineMessage, Part } from "./line-state.ts";

const binary = "application/octet-stream";
export const privateHeaders = {
  "accept-encoding": "identity",
  "cache-control": "no-store",
};

export class Refused extends Error {
  constructor(readonly reason: string) {
    super("Request refused.");
  }
}

export function fileNotice(reason: string, sending = false): PlainKey {
  switch (reason) {
    case "files_off":
      return "line.filesOff";
    case "files_unavailable":
      return "line.filesUnavailable";
    case "file_expired":
      return "line.fileExpired";
    case "file_size":
      return sending ? "line.fileUnsafe" : "line.fileSize";
    default:
      return sending ? "line.fileUnsafe" : "line.fileInvalid";
  }
}

export const hasFiles = (message: LineMessage) =>
  message.files !== undefined || message.fileError !== undefined;

export function checkAlbum(message: LineMessage) {
  const files = message.files;
  if (message.fileError) return message.fileError;
  if (!files?.length || !Array.isArray(files)) return "input";
  if (files.length > 10) return "file_size";
  const ids = new Set<string>();
  const parts = new Set<string>();
  for (const file of files) {
    if (
      !file ||
      typeof file.id !== "string" ||
      typeof file.part !== "string" ||
      typeof file.caption !== "string" ||
      typeof file.name !== "string" ||
      typeof file.mime !== "string" ||
      typeof file.forwarded !== "boolean" ||
      (file.kind !== "document" && file.kind !== "photo") ||
      ids.has(file.id) ||
      parts.has(file.part)
    )
      return "input";
    if (
      !Number.isSafeInteger(file.size) ||
      file.size <= 0 ||
      file.size > 20 * 1024 * 1024
    )
      return "file_size";
    ids.add(file.id);
    parts.add(file.part);
  }
}

// Count even chunked responses. Never put a server's body in an error.
async function bytes(response: Response, max: number, exact: boolean) {
  const reader = response.body?.getReader();
  if (!reader) throw new Refused("input");
  try {
    const length = response.headers.get("content-length");
    if (
      exact &&
      (response.headers.get("content-type")?.toLowerCase() !== binary ||
        (response.headers.get("content-encoding") ?? "identity") !==
          "identity" ||
        (length !== null && (!/^\d+$/.test(length) || Number(length) !== max)))
    )
      throw new Refused("input");
    const data = Buffer.alloc(max);
    let used = 0;
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      if (value.length > max - used) throw new Refused("file_size");
      data.set(value, used);
      used += value.length;
    }
    if (exact && used !== max) throw new Refused("input");
    return data.subarray(0, used);
  } finally {
    await reader.cancel().catch(() => undefined);
  }
}

export function download(response: Response, size: number) {
  return bytes(response, size, true);
}

export async function lineJson(response: Response) {
  try {
    return JSON.parse((await bytes(response, 64 * 1024, false)).toString());
  } catch {
    return null;
  }
}

export async function receipt(
  response: Response,
): Promise<{ id: string; at?: string }> {
  const result = await lineJson(response);
  if (result?.ok !== true || typeof result.data?.id !== "string")
    throw new NetworkError("Zack did not confirm the answer.");
  return {
    id: result.data.id,
    ...(typeof result.data.at === "string" && { at: result.data.at }),
  };
}

export function uploadHeaders({ linkId, replyTo, ref, file, used, set }: Part) {
  if (!file) throw new Refused("input");
  const { name, mime, kind } = file;
  const meta = Buffer.from(
    JSON.stringify({ linkId, replyTo, ref, name, mime, kind, used, set }),
  ).toString("base64url");
  if (meta.length > 4096) throw new Refused("input");
  return { ...privateHeaders, "content-type": binary, "x-line-meta": meta };
}
