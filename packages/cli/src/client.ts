import { createHash, randomUUID } from "node:crypto";
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import type {
  Envelope,
  ErrorCode,
  ErrorDetails,
  ManifestEntry,
} from "@zack/core/contract";
import { embeddedVersion } from "./embedded.ts";

export const directory = join(
  process.env.XDG_CONFIG_HOME || join(homedir(), ".config"),
  "zack",
);
export function profile() {
  const name = process.env.ZACK_PROFILE || "default";
  if (!/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/.test(name))
    throw new Error(
      "Profile names use letters, numbers, hyphens and underscores.",
    );
  return name;
}
const configPath = () =>
  join(
    directory,
    profile() === "default" ? "config.json" : `profile-${profile()}.json`,
  );
export const logout = () => rm(configPath(), { force: true });
const staleAfter = 5 * 60_000;
export type Credentials = { url: string; token: string };

export class RemoteError extends Error {
  readonly code: ErrorCode;
  readonly hint?: string;
  constructor(
    code: ErrorCode,
    message: string,
    hint?: string,
    readonly details?: ErrorDetails,
  ) {
    super(message);
    this.code = code;
    this.hint = hint;
  }
}

export async function readJson(path: string) {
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
export async function saveJson(path: string, data: unknown) {
  await mkdir(dirname(path), { recursive: true, mode: 0o700 });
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
export async function getConfig() {
  const saved = await readJson(configPath());
  const url = process.env.ZACK_URL || saved?.url;
  const sameOrigin =
    !process.env.ZACK_URL ||
    (!!saved?.url &&
      URL.parse(process.env.ZACK_URL)?.href === URL.parse(saved.url)?.href);
  const token =
    process.env.ZACK_TOKEN || (sameOrigin ? saved?.token : undefined);
  return {
    url: typeof url === "string" && url ? url : undefined,
    token: typeof token === "string" && token ? token : undefined,
  };
}
export async function getCredentials(): Promise<Credentials | null> {
  const { url, token } = await getConfig();
  return url && token ? { url: normalizeUrl(url), token } : null;
}
export async function saveCredentials(credentials: Credentials) {
  await saveJson(configPath(), credentials);
}

export async function request<T>(
  credentials: Credentials,
  path: string,
  input?: unknown,
  via = "cli",
): Promise<T> {
  const response = await fetchApi(
    credentials.url,
    path,
    {
      method: input === undefined ? "GET" : "POST",
      body: input === undefined ? undefined : JSON.stringify(input),
      headers: { "content-type": "application/json", "x-zack-via": via },
    },
    credentials.token,
  );
  void warnVersion(
    credentials.url,
    response.headers.get("x-zack-version"),
  ).catch(() => undefined);
  return responseData<T>(response);
}

const checkedVersions = new Set<string>();
async function warnVersion(url: string, version: string | null) {
  if (!version || version === embeddedVersion || checkedVersions.has(url))
    return;
  checkedVersions.add(url);
  const key = createHash("sha256").update(url).digest("hex").slice(0, 24);
  const day = Math.floor(Date.now() / 86_400_000);
  await mkdir(directory, { recursive: true, mode: 0o700 });
  await writeFile(join(directory, `version-${key}-${day}`), "", {
    flag: "wx",
    mode: 0o600,
  });
  console.error(
    `Zack CLI ${embeddedVersion} differs from the server. Run zack update.`,
  );
  await rm(join(directory, `version-${key}-${day - 1}`), { force: true });
}

export class NetworkError extends Error {}

export async function fetchApi(
  url: string,
  path: string,
  init?: RequestInit,
  token?: string,
) {
  const headers = new Headers(init?.headers);
  if (token) headers.set("authorization", `Bearer ${token}`);
  try {
    return await fetch(`${url}${path}`, {
      ...init,
      headers,
      redirect: "error",
      signal: AbortSignal.timeout(15_000),
    });
  } catch {
    throw new NetworkError(
      "Cannot reach Zack. Check ZACK_URL and your network, then run zack doctor.",
    );
  }
}

export async function responseData<T>(response: Response): Promise<T> {
  const result: Envelope<T> | null = await response.json().catch(() => null);
  if (!result)
    throw new Error(`Invalid server response (HTTP ${response.status}).`);
  if (!result.ok)
    throw new RemoteError(
      result.error.code,
      result.error.message,
      result.error.hint,
      { blockers: result.error.blockers, next: result.error.next },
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
  const path = manifestPath(credentials);
  const cached = await readJson(path);
  if (
    !refresh &&
    Array.isArray(cached?.manifest) &&
    Date.now() - cached.at < staleAfter
  )
    return cached.manifest;
  return (await refreshManifest(credentials)).manifest;
}

function manifestPath(credentials: Credentials) {
  const key = createHash("sha256")
    .update(credentials.url)
    .update(credentials.token)
    .digest("hex")
    .slice(0, 24);
  return join(directory, `ops-${key}.json`);
}

export async function refreshManifest(credentials: Credentials) {
  const path = manifestPath(credentials);
  const cached = await readJson(path);
  const response = await fetchApi(
    credentials.url,
    "/api/v1/ops",
    undefined,
    credentials.token,
  );
  const manifest = await responseData<ManifestEntry[]>(response);
  if (!Array.isArray(manifest))
    throw new Error("Zack returned an invalid operation catalog.");
  const version = response.headers.get("x-zack-version");
  const fresh =
    cached?.version === version &&
    Date.now() - cached.at < staleAfter &&
    JSON.stringify(cached.manifest) === JSON.stringify(manifest);
  await saveJson(path, { at: Date.now(), version, manifest });
  return { manifest, version, fresh };
}

export async function uploadFile(credentials: Credentials, file: File) {
  const body = new FormData();
  body.set("file", file);
  const response = await fetchApi(
    credentials.url,
    "/api/v1/files",
    { method: "POST", body },
    credentials.token,
  );
  return responseData<{ id: string }>(response);
}
