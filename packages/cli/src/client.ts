import { createHash, randomUUID } from "node:crypto";
import { mkdir, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import type {
  Envelope,
  ErrorCode,
  ErrorDetails,
  ManifestEntry,
} from "@zack/core/contract";
import { embeddedVersion } from "./embedded.ts";
import { keychainDelete, keychainGet, keychainSet } from "./keychain.ts";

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
export const configPath = () =>
  join(
    directory,
    profile() === "default" ? "config.json" : `profile-${profile()}.json`,
  );
const staleAfter = 5 * 60_000;
export type Credentials = { url: string; token: string; cacheKey?: string };

/** OAuth tokens of this installation's agent connection. */
export type OAuthTokens = {
  accessToken: string;
  refreshToken: string;
  expiresAt: number;
};
/** A device approval this profile is waiting for (short-lived). */
export type Pending = {
  clientId: string;
  deviceCode: string;
  userCode: string;
  verificationUri: string;
  expiresAt: number;
  interval: number;
};
/**
 * The profile file (mode 0600). OAuth tokens live in the OS keychain when one
 * works (`oauth.store: "keychain"`), otherwise in this file.
 */
export type Profile = {
  url?: string;
  token?: string;
  oauth?: {
    clientId: string;
    store: "keychain" | "file";
    tokens?: OAuthTokens;
  };
  pending?: Pending;
  name?: string;
  /** From `zack connect`: applied once the human approved. */
  start?: string;
  can?: string[];
};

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
export async function readProfile(): Promise<Profile> {
  return (await readJson(configPath())) ?? {};
}
export async function writeProfile(next: Profile) {
  await saveJson(configPath(), next);
}
const account = () => `${profile()}`;
export async function oauthTokens(saved: Profile) {
  if (!saved.oauth) return null;
  if (saved.oauth.store === "file") return saved.oauth.tokens ?? null;
  const text = await keychainGet(account());
  try {
    return text ? (JSON.parse(text) as OAuthTokens) : null;
  } catch {
    return null;
  }
}
/** Stores fresh tokens: keychain first, else the 0600 profile file. */
export async function storeTokens(
  saved: Profile,
  clientId: string,
  tokens: OAuthTokens,
) {
  const inKeychain = await keychainSet(account(), JSON.stringify(tokens));
  const next: Profile = {
    ...saved,
    token: undefined,
    pending: undefined,
    oauth: inKeychain
      ? { clientId, store: "keychain" }
      : { clientId, store: "file", tokens },
  };
  await writeProfile(next);
  return next;
}
export async function logout() {
  const saved = await readProfile();
  if (saved.oauth && saved.url) {
    // Ends the connection on the server, so Zack shows it as disconnected.
    await getCredentials()
      .then(async (credentials) => {
        if (!credentials) return;
        const me = (await invoke(credentials, "me", {})) as {
          connection?: { id: string };
        };
        if (me.connection)
          await invoke(credentials, "connection.revoke", {
            id: me.connection.id,
          });
      })
      .catch(() => undefined);
    const tokens = await oauthTokens(saved);
    if (tokens)
      await fetchApi(saved.url, "/api/auth/oauth2/revoke", {
        method: "POST",
        headers: { "content-type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({
          token: tokens.refreshToken,
          token_type_hint: "refresh_token",
          client_id: saved.oauth.clientId,
        }),
      }).catch(() => undefined);
  }
  if (saved.oauth?.store === "keychain") await keychainDelete(account());
  await rm(configPath(), { force: true });
  // Keep the host, so `zack connect` alone reconnects.
  if (saved.url) await writeProfile({ url: saved.url });
}
export async function getConfig() {
  const saved = await readProfile();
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
    /** A browser-approved connection is stored for this host. */
    connected: !process.env.ZACK_TOKEN && sameOrigin && !!saved.oauth,
  };
}

/** Exchanges the refresh token; one process at a time per profile. */
async function refreshed(url: string): Promise<OAuthTokens> {
  const lock = `${configPath()}.lock`;
  const started = Date.now();
  for (;;) {
    try {
      await mkdir(lock);
      break;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
      const age = await stat(lock)
        .then((info) => Date.now() - info.mtimeMs)
        .catch(() => 0);
      if (age > 30_000) await rm(lock, { recursive: true, force: true });
      else if (Date.now() - started > 20_000)
        throw new Error(`Another zack process holds ${lock}.`);
      else await new Promise((resolve) => setTimeout(resolve, 150));
    }
  }
  try {
    // Another process may have refreshed while this one waited.
    const current = await readProfile();
    const tokens = await oauthTokens(current);
    if (!current.oauth || !tokens) throw disconnected();
    if (tokens.expiresAt - Date.now() > 60_000) return tokens;
    const response = await fetchApi(url, "/api/auth/oauth2/token", {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "refresh_token",
        refresh_token: tokens.refreshToken,
        client_id: current.oauth.clientId,
        resource: `${url}/mcp`,
      }),
    });
    const body = await response.json().catch(() => null);
    if (!response.ok || typeof body?.access_token !== "string") {
      if (response.status >= 400 && response.status < 500) throw disconnected();
      throw new Error(
        `Zack could not refresh the sign-in (HTTP ${response.status}).`,
      );
    }
    const next: OAuthTokens = {
      accessToken: body.access_token,
      refreshToken: body.refresh_token ?? tokens.refreshToken,
      expiresAt: Date.now() + (Number(body.expires_in) || 900) * 1000,
    };
    await storeTokens(current, current.oauth.clientId, next);
    return next;
  } finally {
    await rm(lock, { recursive: true, force: true });
  }
}
export const disconnected = () =>
  new RemoteError(
    "unauthorized",
    "This agent is no longer connected to Zack (disconnected or expired).",
    "Run zack connect and send your human the approval link.",
  );

/**
 * The credential every command uses: `ZACK_TOKEN`, a saved `zk_` token, or
 * this installation's OAuth connection with a fresh access token.
 */
export async function getCredentials(): Promise<Credentials | null> {
  const { url, token, connected } = await getConfig();
  if (!url) return null;
  const origin = normalizeUrl(url);
  if (token) return { url: origin, token };
  if (!connected) return null;
  const saved = await readProfile();
  let tokens = await oauthTokens(saved);
  if (!tokens || !saved.oauth) return null;
  if (tokens.expiresAt - Date.now() < 60_000) tokens = await refreshed(origin);
  return {
    url: origin,
    token: tokens.accessToken,
    cacheKey: `${profile()}:${saved.oauth.clientId}`,
  };
}
/**
 * Credentials for a long-running `zack mcp` bridge: fresh per call (access
 * tokens are short-lived), but always the server and connection it started
 * with.
 */
export function bridgeCredentials(
  start: Credentials,
  load: () => Promise<Credentials | null> = getCredentials,
) {
  const pinned = identity(start);
  return async () => {
    const current = await load();
    if (current && identity(current) === pinned) return current;
    throw new RemoteError(
      "unauthorized",
      "Zack's sign-in changed since this MCP server started (other server, connection or logout).",
      "Start a new session so the zack MCP server restarts with the current sign-in.",
    );
  };
}
/** Server plus connection: the `zcn` claim of an OAuth token, else the token. */
function identity({ url, token }: Credentials) {
  let connection = token;
  try {
    const claims = JSON.parse(
      Buffer.from(token.split(".")[1] ?? "", "base64url").toString(),
    );
    if (typeof claims?.zcn === "string") connection = `zcn:${claims.zcn}`;
  } catch {}
  return `${url} ${connection}`;
}
/** Alias for other local services (runner): read the stored credential. */
export const readCredential = getCredentials;
export async function saveCredentials(credentials: Credentials) {
  await writeProfile({ url: credentials.url, token: credentials.token });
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
    .update(credentials.cacheKey ?? credentials.token)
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
