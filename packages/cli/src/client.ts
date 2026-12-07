import { createHash, randomUUID } from "node:crypto";
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import type { Envelope, ErrorCode, ManifestEntry } from "@zack/core/contract";

const directory = join(
  process.env.XDG_CONFIG_HOME || join(homedir(), ".config"),
  "zack",
);
const configPath = join(directory, "config.json");
const staleAfter = 5 * 60_000;
export type Credentials = { url: string; token: string };

export class RemoteError extends Error {
  readonly code: ErrorCode;
  readonly hint?: string;
  constructor(code: ErrorCode, message: string, hint?: string) {
    super(message);
    this.code = code;
    this.hint = hint;
  }
}

async function readJson(path: string) {
  try {
    return JSON.parse(await readFile(path, "utf8"));
  } catch (error) {
    if (
      error instanceof SyntaxError ||
      (error as NodeJS.ErrnoException).code === "ENOENT"
    )
      return null;
    throw error;
  }
}
async function saveJson(path: string, data: unknown) {
  await mkdir(directory, { recursive: true, mode: 0o700 });
  const temp = `${path}.${randomUUID()}.tmp`;
  try {
    await writeFile(temp, JSON.stringify(data), { mode: 0o600, flag: "wx" });
    await rename(temp, path);
  } finally {
    await rm(temp, { force: true });
  }
}
export function normalizeUrl(address: string) {
  const url = new URL(address);
  if (
    !["http:", "https:"].includes(url.protocol) ||
    url.username ||
    url.password ||
    url.search ||
    url.hash
  ) {
    throw new Error(
      "Provide an HTTP(S) Zack URL without credentials, query or fragment.",
    );
  }
  return url.href.replace(/\/+$/, "");
}
export async function getCredentials(): Promise<Credentials | null> {
  const saved = await readJson(configPath);
  const url = process.env.ZACK_URL || saved?.url;
  const token = process.env.ZACK_TOKEN || saved?.token;
  return typeof url === "string" && typeof token === "string"
    ? { url: normalizeUrl(url), token }
    : null;
}
export async function saveCredentials(credentials: Credentials) {
  await saveJson(configPath, credentials);
}

export async function request<T>(
  credentials: Credentials,
  path: string,
  input?: unknown,
  via = "cli",
): Promise<T> {
  const response = await fetch(`${credentials.url}${path}`, {
    method: input === undefined ? "GET" : "POST",
    headers: {
      authorization: `Bearer ${credentials.token}`,
      "content-type": "application/json",
      "x-zack-via": via,
    },
    body: input === undefined ? undefined : JSON.stringify(input),
    redirect: "error",
    signal: AbortSignal.timeout(30_000),
  });
  const result: Envelope<T> | null = await response.json().catch(() => null);
  if (!result)
    throw new Error(`Invalid server response (HTTP ${response.status}).`);
  if (!result.ok)
    throw new RemoteError(
      result.error.code,
      result.error.message,
      result.error.hint,
    );
  return result.data;
}

export function invoke(
  credentials: Credentials,
  name: string,
  input: unknown,
  via?: string,
) {
  return request(
    credentials,
    `/api/v1/op/${encodeURIComponent(name)}`,
    input,
    via,
  );
}

export async function getManifest(
  credentials: Credentials,
  refresh = false,
): Promise<ManifestEntry[]> {
  const key = createHash("sha256")
    .update(credentials.url)
    .digest("hex")
    .slice(0, 24);
  const path = join(directory, `ops-${key}.json`);
  const cached = await readJson(path);
  if (
    !refresh &&
    Array.isArray(cached?.manifest) &&
    Date.now() - cached.at < staleAfter
  )
    return cached.manifest;
  const manifest = await request<ManifestEntry[]>(credentials, "/api/v1/ops");
  await saveJson(path, { at: Date.now(), manifest });
  return manifest;
}
