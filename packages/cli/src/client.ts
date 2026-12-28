import { spawn } from "node:child_process";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { once } from "node:events";
import { readdir, readFile, realpath, stat } from "node:fs/promises";
import { homedir, hostname } from "node:os";
import { dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { operationPath } from "@zack/client/source";
import { threadIdPattern } from "@zack/core/access";
import type {
  Envelope,
  ErrorCode,
  ErrorDetails,
  ManifestEntry,
} from "@zack/core/contract";
import { fileTransferMs } from "@zack/core/file-limit";
import { embeddedVersion } from "./embedded.ts";
import { mkdir, rename, rm, rmdir, unlink, writeFile } from "./home-fs.ts";
import {
  KeychainUnavailable,
  keychainDelete,
  keychainGet,
  keychainSet,
} from "./keychain.ts";
import { profile } from "./profile.ts";
import { trustedHttp } from "./trusted-http.ts";

export const directory = join(
  process.env.XDG_CONFIG_HOME || join(homedir(), ".config"),
  "zack",
);
export { profile };
export const configPath = () =>
  join(
    directory,
    profile() === "default" ? "config.json" : `profile-${profile()}.json`,
  );
const staleAfter = 5 * 60_000;
export type Credentials = {
  url: string;
  token: string;
  skipUpdate?: boolean;
  cacheKey?: string;
  signal?: AbortSignal;
  /** The access token now: it lasts 15 minutes, a wait or a stream longer. */
  renew?: () => Promise<string>;
};
export const currentToken = (credentials: Credentials) =>
  credentials.renew?.() ?? credentials.token;

/** OAuth tokens of this installation's agent connection. */
export type OAuthTokens = {
  accessToken: string;
  refreshToken: string;
  expiresAt: number;
};
/** A device approval this profile is waiting for (short-lived). */
export type Pending = {
  /** Older profiles stored the request origin and setup options at the top level. */
  origin?: string;
  start?: string;
  can?: string[];
  name?: string;
  clientId: string;
  deviceCode: string;
  userCode: string;
  verificationUri: string;
  expiresAt: number;
  interval: number;
  /** New approvals can be redeemed only by the call that names this request. */
  bound?: boolean;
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
    /**
     * When the server refused this sign-in for good. Nothing asks with it
     * again; storing the tokens of a new approval replaces the whole entry.
     */
    lostAt?: string;
    /**
     * The refresh under way, saved before it is sent: the server repeats a
     * lost answer only for the same id. Gone once an answer is stored.
     */
    attempt?: string;
  };
  pending?: Pending;
  /** Approval whose credentials were stored, so setup can run separately. */
  approvedCode?: string;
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
const account = () =>
  `${profile()}:${createHash("sha256").update(directory).digest("hex").slice(0, 24)}`;
/** A keychain entry names whose it is; entries of older versions do not. */
type KeychainEntry = OAuthTokens & { url?: string; clientId?: string };
/**
 * This profile's tokens. The keychain slot outlives a switch to another
 * server and is written before the profile, so an entry counts only when it
 * belongs to the connection `saved` names: a token never goes elsewhere.
 */
export async function oauthTokens(
  saved: Profile,
  signal?: AbortSignal,
): Promise<OAuthTokens | null> {
  const tokens = await readTokens(saved, signal);
  if (!tokens && saved.oauth?.store === "keychain")
    throw new KeychainUnavailable();
  return tokens;
}

async function readTokens(saved: Profile, signal?: AbortSignal) {
  const { oauth } = saved;
  if (!oauth) return null;
  if (oauth.store === "file") return oauth.tokens ?? null;
  const own = (entry: string | null) => {
    try {
      const { url, clientId, ...tokens }: KeychainEntry = JSON.parse(
        entry ?? "",
      );
      const client =
        clientId ??
        JSON.parse(
          Buffer.from(
            tokens.accessToken.split(".")[1] ?? "",
            "base64url",
          ).toString(),
        ).azp;
      return client === oauth.clientId && (!url || url === saved.url)
        ? tokens
        : null;
    } catch {
      return null;
    }
  };
  return (
    own(await keychainGet(account(), signal)) ??
    // Older versions shared a slot across config directories.
    own(await keychainGet(profile(), signal))
  );
}
/**
 * Stores fresh tokens: keychain first, else the 0600 profile file. No caller
 * can cancel it: these may be the only valid tokens of the connection. A
 * keychain that does not answer in `keychainMs` counts as unusable.
 */
export async function storeTokens(
  saved: Profile,
  clientId: string,
  tokens: OAuthTokens,
  keychainMs = 5_000,
) {
  const inKeychain = await keychainSet(
    account(),
    JSON.stringify({ ...tokens, url: saved.url, clientId } as KeychainEntry),
    AbortSignal.timeout(keychainMs),
  );
  const next: Profile = {
    ...saved,
    token: undefined,
    oauth: inKeychain
      ? { clientId, store: "keychain" }
      : { clientId, store: "file", tokens },
  };
  await writeProfile(next);
  return next;
}
export async function logout() {
  const saved = await readProfile();
  const timeout = AbortSignal.timeout(5_000);
  let unavailable = false;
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
      .catch((error) => {
        unavailable = error instanceof KeychainUnavailable;
      });
    const tokens = unavailable
      ? null
      : await oauthTokens(saved).catch(() => null);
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
  const removed =
    saved.oauth?.store !== "keychain" ||
    (await keychainDelete(account(), unavailable ? timeout : undefined));
  await rm(configPath(), { force: true });
  // Keep the host, so `zack connect` alone reconnects.
  if (saved.url) await writeProfile({ url: saved.url });
  return removed;
}
/** Pass null to read only the saved profile; a URL takes precedence over the environment. */
export async function getConfig(explicitUrl?: string | null) {
  const saved = await readProfile();
  const override =
    explicitUrl === null ? undefined : (explicitUrl ?? process.env.ZACK_URL);
  const url = override || saved?.url;
  const sameOrigin =
    !override ||
    (!!saved?.url && URL.parse(override)?.href === URL.parse(saved.url)?.href);
  // A named profile holding an agent connection is that agent, even where
  // a person's ZACK_TOKEN is set (a harness started with their token).
  const envToken =
    explicitUrl === null || (profile() !== "default" && saved.oauth)
      ? undefined
      : process.env.ZACK_TOKEN;
  const file = process.env.ZACK_TOKEN_FILE;
  const fileToken =
    file &&
    process.env.ZACK_URL &&
    explicitUrl !== null &&
    (!explicitUrl ||
      normalizeUrl(explicitUrl) === normalizeUrl(process.env.ZACK_URL))
      ? validToken((await readFile(file, "utf8")).trim())
      : undefined;
  const token =
    fileToken ?? (envToken || (sameOrigin ? saved?.token : undefined));
  return {
    url: typeof url === "string" && url ? url : undefined,
    token: token ? validToken(token) : undefined,
    /** A browser-approved connection is stored for this host. */
    connected:
      fileToken === undefined && !envToken && sameOrigin && !!saved.oauth,
  };
}

const refreshDeadline = 60_000;
const staleLock = 2 * refreshDeadline;

async function recoverLock(lock: string) {
  const snapshot = await stat(lock).catch(() => undefined);
  if (!snapshot) return false;
  const entries = await readdir(lock).catch(() => []);
  const [name] = entries;
  const ownerFile =
    entries.length === 1 && /^owner-[a-f0-9-]+\.json$/.test(name)
      ? join(lock, name)
      : undefined;
  const owner = ownerFile && (await readJson(ownerFile));
  let dead = false;
  if (
    owner &&
    owner.host === hostname() &&
    Number.isSafeInteger(owner.pid) &&
    owner.pid > 0
  ) {
    try {
      process.kill(owner.pid, 0);
      return false;
    } catch (error) {
      dead = (error as NodeJS.ErrnoException).code === "ESRCH";
      if (!dead) return false;
    }
  }
  if (!dead && Date.now() - snapshot.mtimeMs <= staleLock) return false;
  try {
    const current = await stat(lock);
    if (current.ino !== snapshot.ino || current.mtimeMs !== snapshot.mtimeMs)
      return false;
    if (ownerFile) await unlink(ownerFile);
    else if (entries.length) return false;
    await rmdir(lock);
    return true;
  } catch (error) {
    if (
      ["ENOENT", "ENOTEMPTY"].includes(
        (error as NodeJS.ErrnoException).code ?? "",
      )
    )
      return false;
    throw error;
  }
}

export class ProfileBusy extends Error {}

/** Serialize device approval and OAuth refresh writes to the same profile. */
export function withProfileLock<T>(
  work: () => Promise<T>,
  deadline = Date.now() + 20_000,
) {
  return withOwnedLock(`${configPath()}.lock`, work, deadline);
}

export async function withOwnedLock<T>(
  lock: string,
  work: () => Promise<T>,
  deadline: number,
): Promise<T> {
  await mkdir(dirname(lock), { recursive: true, mode: 0o700 });
  const ownerFile = join(lock, `owner-${randomUUID()}.json`);
  for (;;) {
    try {
      await mkdir(lock, { mode: 0o700 });
      break;
    } catch (error) {
      const code = (error as NodeJS.ErrnoException).code;
      // Windows can return EPERM while the previous owner removes the directory.
      if (
        code !== "EEXIST" &&
        !(process.platform === "win32" && code === "EPERM")
      )
        throw error;
      if (await recoverLock(lock)) continue;
      if (Date.now() >= deadline)
        throw new ProfileBusy(
          `Another Zack process holds ${lock}. Remove this lock only if its owner has stopped.`,
        );
      await new Promise((resolve) =>
        setTimeout(resolve, Math.max(0, Math.min(150, deadline - Date.now()))),
      );
    }
  }
  try {
    await writeFile(
      ownerFile,
      JSON.stringify({ pid: process.pid, host: hostname() }),
      { flag: "wx", mode: 0o600 },
    );
  } catch (error) {
    await rmdir(lock).catch(() => undefined);
    throw error;
  }
  try {
    return await work();
  } finally {
    // If a successor reclaimed the lock, its owner file has a different name.
    const released = await unlink(ownerFile).then(
      () => true,
      (error: NodeJS.ErrnoException) => {
        if (error.code !== "ENOENT") throw error;
        return false;
      },
    );
    if (released) await rmdir(lock);
  }
}
const stopSignals = ["SIGINT", "SIGTERM", "SIGHUP"] as const;
/**
 * A harness ends its MCP bridge, launchd its runner and a person a command
 * with a signal, at any moment. Between a refresh and storing its answer that
 * would throw the connection's only valid token away, so the signal waits
 * until `work` is done, at most five seconds.
 */
async function uninterrupted<T>(work: () => Promise<T>): Promise<T> {
  const waiting = new Set<NodeJS.Signals>();
  let grace: ReturnType<typeof setTimeout> | undefined;
  const release = () => {
    clearTimeout(grace);
    for (const name of stopSignals) process.off(name, hold);
    // Whoever listens (untilStopped) has heard it already.
    for (const name of waiting)
      if (!process.listenerCount(name)) process.kill(process.pid, name);
    waiting.clear();
  };
  const hold = (name: NodeJS.Signals) => {
    waiting.add(name);
    grace ??= setTimeout(release, 5_000);
  };
  for (const name of stopSignals) process.on(name, hold);
  try {
    return await work();
  } finally {
    release();
  }
}

/** The server's answers that a refresh token will never be good again. */
const refusedForGood = ["invalid_grant", "invalid_client"];

/** Notes in the profile that its sign-in is gone, so nothing asks with it again. */
async function noteLost(current: Profile) {
  if (!current.oauth || current.oauth.lostAt) return;
  await writeProfile({
    ...current,
    oauth: { ...current.oauth, lostAt: new Date().toISOString() },
  });
}
/**
 * The same from outside a refresh, for the access token that was refused (or
 * null: there was none). False when the profile holds another one by now: a
 * new approval is never taken for the lost one.
 */
export function loseSignIn(refused: string | null) {
  return withProfileLock(async () => {
    const current = await readProfile();
    const tokens = await oauthTokens(current);
    if (!current.oauth || (tokens?.accessToken ?? null) !== refused)
      return false;
    await noteLost(current);
    return true;
  });
}

/** The access token the last recheck got. */
let rechecked: string | undefined;
/**
 * After the server refused an access token: whether this profile's sign-in is
 * still worth using. Another token there by now is; otherwise one refresh
 * tells whether the sign-in is gone (false, and the profile says so). Refused
 * again with the token that refresh brought, it is gone too (its approval ran
 * out). Throws when the server cannot be asked.
 */
export async function recheckSignIn(refused: string) {
  const { connected } = await getConfig();
  const saved = await readProfile();
  if (!connected || !saved.oauth || !saved.url || saved.oauth.lostAt)
    return false;
  if (refused === rechecked) return !(await loseSignIn(refused));
  try {
    const tokens = await refreshed(
      normalizeUrl(saved.url),
      saved.oauth.clientId,
      undefined,
      undefined,
      refused,
    );
    rechecked = tokens.accessToken;
    return true;
  } catch (error) {
    // Refused for good, or replaced by a new approval meanwhile.
    if (error instanceof RemoteError && error.code === "unauthorized")
      return !(await readProfile()).oauth?.lostAt;
    throw error;
  }
}

/**
 * Waits, without one call to the server, until this profile holds a sign-in
 * worth trying: a new approval, or another token than the refused one. The
 * saved profile is the only thing it reads.
 */
export async function signInReturned(
  signal: AbortSignal,
  refused?: string,
  onTick?: () => Promise<void>,
  everyMs = 5_000,
) {
  while (!signal.aborted) {
    await onTick?.();
    await sleep(everyMs, undefined, { signal }).catch(() => undefined);
    const usable = await getConfig().then(
      async ({ url, token, connected }) =>
        !!url &&
        (connected
          ? !(await readProfile()).oauth?.lostAt
          : !!token && token !== refused),
      () => false,
    );
    if (usable) return;
  }
}

/** Exchanges the refresh token; one process at a time per profile. */
async function refreshed(
  url: string,
  clientId: string,
  deadline?: number,
  signal?: AbortSignal,
  /** The server refused this access token: ask even if it looks valid. */
  refused?: string,
): Promise<OAuthTokens> {
  const timeout = deadline === undefined ? refreshDeadline : 8_000;
  const pollBy =
    deadline === undefined ? undefined : deadline - timeout - 1_000;
  return withProfileLock(async () => {
    // Another process may have refreshed while this one waited.
    let current = await readProfile();
    const { oauth } = current;
    if (current.url !== url || oauth?.clientId !== clientId)
      throw disconnected();
    if (oauth.lostAt) throw disconnected(oauth.lostAt);
    let tokens = await oauthTokens(current, signal);
    signal?.throwIfAborted();
    if (!tokens) throw disconnected();
    if (
      tokens.accessToken !== refused &&
      tokens.expiresAt - Date.now() > 60_000
    )
      return tokens;
    // The repeated answer to a refresh of yesterday carries an access token
    // that is over by now, and a good refresh token: that one goes next.
    for (let repeated = false; ; repeated = true) {
      if (pollBy !== undefined && Date.now() >= pollBy)
        throw new ProfileBusy(
          "The setup budget is too short to refresh the sign-in.",
        );
      [current, tokens] = await exchange(current, clientId, tokens, timeout);
      if (repeated || tokens.expiresAt - Date.now() > 60_000) return tokens;
    }
  }, pollBy);
}

/** One refresh under the profile lock, stored before it returns. */
async function exchange(
  saved: Profile,
  clientId: string,
  tokens: OAuthTokens,
  timeout: number,
): Promise<[Profile, OAuthTokens]> {
  const { url, oauth } = saved;
  if (!url || !oauth) throw disconnected();
  const attempt = oauth.attempt ?? randomBytes(32).toString("base64url");
  const current = { ...saved, oauth: { ...oauth, attempt } };
  if (!oauth.attempt) await writeProfile(current);
  // From here on the stored token may be spent: no caller's signal counts.
  return uninterrupted(async () => {
    const response = await fetchApi(
      url,
      "/api/auth/oauth2/token",
      {
        method: "POST",
        headers: {
          "content-type": "application/x-www-form-urlencoded",
          "x-zack-refresh-attempt": attempt,
        },
        body: new URLSearchParams({
          grant_type: "refresh_token",
          refresh_token: tokens.refreshToken,
          client_id: clientId,
          resource: `${url}/mcp`,
        }),
      },
      undefined,
      timeout,
    );
    const body = await response.json().catch(() => null);
    if (!response.ok || typeof body?.access_token !== "string") {
      // Too many requests, a proxy's page or a captive portal says nothing
      // about the sign-in; only the token endpoint's own words do.
      if (!response.ok && refusedForGood.includes(body?.error)) {
        await noteLost(current).catch(() => undefined);
        throw disconnected();
      }
      throw new NetworkError(
        `Zack could not refresh the sign-in (HTTP ${response.status}). Try again later.`,
      );
    }
    const seconds = Number(body.expires_in ?? 900);
    const next: OAuthTokens = {
      accessToken: body.access_token,
      refreshToken: body.refresh_token ?? tokens.refreshToken,
      expiresAt: Date.now() + (Number.isFinite(seconds) ? seconds : 900) * 1000,
    };
    return [await storeTokens(current, clientId, next), next];
  });
}
const connectAgain = "Run zack connect and send your human the approval link.";
export const disconnected = (since?: string) =>
  new RemoteError(
    "unauthorized",
    `This agent is no longer connected to Zack (disconnected or expired${since ? `, noticed ${since.slice(0, 16).replace("T", " ")} UTC` : ""}).`,
    connectAgain,
  );

/**
 * The credential every command uses: `ZACK_TOKEN`, a saved `zk_` token, or
 * this installation's OAuth connection with a fresh access token.
 */
function validToken(token: string) {
  if (typeof token !== "string" || !token || /[^!-~]/.test(token))
    throw new Error("Invalid Zack credential format.");
  return token;
}
export async function getCredentials(
  signal?: AbortSignal,
  explicitUrl?: string | null,
  deadline?: number,
): Promise<Credentials | null> {
  const load = async (read = oauthTokens) => {
    const { url, token, connected } = await getConfig(explicitUrl);
    if (!url) return null;
    const origin = normalizeUrl(url);
    if (token) return { url: origin, token };
    if (!connected) return null;
    const saved = await readProfile();
    if (!saved.url || normalizeUrl(saved.url) !== origin || !saved.oauth)
      return null;
    if (saved.oauth.lostAt) throw disconnected(saved.oauth.lostAt);
    const tokens = await read(saved, signal);
    signal?.throwIfAborted();
    return { origin, tokens, clientId: saved.oauth.clientId };
  };
  // The keychain slot is shared by approvals on one profile and written just
  // before the profile. A finish reads both under the lock at once; any other
  // caller only when they do not belong together.
  let loaded =
    deadline === undefined
      ? await load(readTokens)
      : await withProfileLock(load, deadline);
  if (deadline === undefined && loaded?.tokens === null)
    loaded = await withProfileLock(load, signal && Date.now() + 1_000);
  if (!loaded) return null;
  if (loaded.token !== undefined) return loaded;
  const { origin, clientId } = loaded;
  if (!loaded.tokens) return null;
  let { tokens } = loaded;
  if (signal && deadline === undefined && tokens.expiresAt <= Date.now())
    throw new TokenExpired(
      "The access token is over and could not be renewed in time.",
    );
  if (
    (!signal || deadline !== undefined) &&
    tokens.expiresAt - Date.now() < 60_000
  )
    tokens = await refreshed(origin, clientId, deadline, signal);
  return {
    url: origin,
    token: validToken(tokens.accessToken),
    cacheKey: `${profile()}:${clientId}`,
    // A caller with a budget (a hook, the setup) makes a few calls at once.
    ...(!signal && {
      renew: async () => {
        if (tokens.expiresAt - Date.now() < 60_000)
          tokens = await refreshed(origin, clientId);
        return tokens.accessToken;
      },
    }),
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
export async function saveCredentials({ url, token }: Credentials) {
  // A refresh under way would write its connection over the new sign-in.
  await withProfileLock(async () => {
    await writeProfile({ url, token });
  });
}
/**
 * Credentials for a hook, whose harness may end it any moment. An expired
 * access token is renewed by a process of its own, which neither the budget
 * nor the harness can stop; the hook waits for it as long as `signal` lets it.
 */
export async function hookCredentials(signal: AbortSignal) {
  try {
    return await getCredentials(signal);
  } catch (error) {
    if (!(error instanceof TokenExpired)) throw error;
  }
  const child = spawn(
    process.execPath,
    [process.argv[1], renewCommand, "--profile", profile()],
    { detached: true, stdio: "ignore", windowsHide: true },
  );
  child.on("error", () => undefined);
  await once(child, "exit", { signal }).catch(() => undefined);
  child.unref();
  return getCredentials(signal);
}
export const renewCommand = "__zack-renew";

export async function request<T>(
  credentials: Credentials,
  path: string,
  input?: unknown,
  via = "cli",
  idempotencyKey?: string,
  session?: string,
): Promise<T> {
  const response = await fetchApi(
    credentials.url,
    path,
    {
      method: input === undefined ? "GET" : "POST",
      signal: credentials.signal,
      body: input === undefined ? undefined : JSON.stringify(input),
      headers: {
        "content-type": "application/json",
        "x-zack-via": via,
        ...(session ? { "x-zack-session": session } : {}),
        ...(idempotencyKey ? { "idempotency-key": idempotencyKey } : {}),
      },
    },
    credentials,
  );
  const data = await responseData<T>(response);
  if (path === operationPath("me") || path === operationPath("prime")) {
    const result = data as {
      actor?: { handle?: string };
      handle?: string;
    } | null;
    await rememberHandle(credentials, result?.actor?.handle ?? result?.handle);
  }
  return data;
}

/** Only a saved connection can update its own local installation. */
export async function rememberHandle(
  credentials: Pick<Credentials, "url" | "cacheKey">,
  handle: unknown,
) {
  if (
    !credentials.cacheKey ||
    typeof handle !== "string" ||
    !/^[a-z0-9][a-z0-9-]{0,79}$/.test(handle)
  )
    return;
  // A busy setup or read-only home must not break a successful request.
  try {
    const { refreshHandle } = await import("./connect-install.ts");
    await refreshHandle(credentials.url, credentials.cacheKey, handle);
  } catch {
    // Try again on the next identity response.
  }
}

export function backgroundCli(...args: string[]) {
  const child = spawn(
    process.execPath,
    [process.argv[1], ...args, "--profile", profile()],
    { detached: true, stdio: "ignore", windowsHide: true },
  );
  child.on("error", () => undefined);
  child.unref();
}
export async function installedCli() {
  const bin = await realpath(join(homedir(), ".local", "bin")).catch(
    () => undefined,
  );
  return bin && join(bin, process.platform === "win32" ? "zack.mjs" : "zack");
}
const checkedVersions = new Map<string, number>();
/**
 * The server runs another version: say so once a day. This CLI works on as it
 * is and never replaces itself; only a person's `zack update` does.
 */
async function noteVersion(url: string, version: string | null) {
  const day = Math.floor(Date.now() / 86_400_000);
  if (
    !version ||
    version === embeddedVersion ||
    checkedVersions.get(url) === day
  )
    return;
  checkedVersions.set(url, day);
  // Only for an installer-owned executable and its pinned distribution.
  if (
    process.env.ZACK_RUNNER_IMMUTABLE === "1" ||
    !trustedHttp(url) ||
    (await realpath(process.argv[1])) !== (await installedCli()) ||
    (await readFile(join(directory, "origin"), "utf8")).trim() !==
      new URL(url).origin
  )
    return;
  const key = createHash("sha256").update(url).digest("hex").slice(0, 24);
  await mkdir(directory, { recursive: true, mode: 0o700 });
  await writeFile(join(directory, `version-${key}-${day}`), "", {
    flag: "wx",
    mode: 0o600,
  });
  // The header is the server's text: print a version or nothing.
  if (/^[\w.+-]{1,80}$/.test(version))
    process.stderr.write(
      `Zack: this CLI is ${embeddedVersion}, the server has ${version}. It works on as it is; your person decides about running \`zack update\`.\n`,
    );
  await rm(join(directory, `version-${key}-${day - 1}`), { force: true });
}

export class NetworkError extends Error {}
export class TokenExpired extends NetworkError {}
/** The server asked to be left alone for a while; nothing was sent. */
export class RetryLater extends NetworkError {
  constructor(readonly at: number) {
    super(
      `Zack asked to wait. Try again in ${Math.max(1, Math.ceil((at - Date.now()) / 1000))} seconds.`,
    );
  }
}
const heldBack = new Map<string, number>();
const endpoint = (url: string, path: string) => url + path.split("?")[0];
/** Every loop calls through here, so none asks again before Retry-After. */
export function respectWait(url: string, path: string) {
  const at = heldBack.get(endpoint(url, path)) ?? 0;
  if (Date.now() < at) throw new RetryLater(at);
}
export function noteWait(url: string, path: string, response: Response) {
  if (response.status !== 429 && response.status !== 503) return;
  // Better Auth names the header X-Retry-After.
  const asked =
    response.headers.get("retry-after") ??
    response.headers.get("x-retry-after");
  if (!asked && response.status === 503) return;
  const seconds = Number(asked ?? 30);
  const ms = Number.isFinite(seconds)
    ? seconds * 1000
    : Date.parse(asked ?? "") - Date.now();
  heldBack.set(
    endpoint(url, path),
    Date.now() + Math.min(15 * 60_000, Math.max(1000, ms || 30_000)),
  );
}

export function localSessionId() {
  const id =
    process.env.ZACK_SESSION_ID ??
    process.env.CODEX_THREAD_ID ??
    process.env.CLAUDE_CODE_SESSION_ID ??
    process.env.GEMINI_SESSION_ID ??
    process.env.T3CODE_THREAD_ID;
  return id && threadIdPattern.test(id) ? id : undefined;
}

export async function fetchApi(
  url: string,
  path: string,
  init?: RequestInit,
  auth?: string | Credentials,
  timeout = 15_000,
) {
  respectWait(url, path);
  const token = typeof auth === "object" ? await currentToken(auth) : auth;
  const headers = new Headers(init?.headers);
  if (token) headers.set("authorization", `Bearer ${validToken(token)}`);
  const api = token && path.startsWith("/api/v1/");
  if (api) headers.set("x-zack-cli-version", embeddedVersion);
  const session = localSessionId();
  if (
    token &&
    path.startsWith("/api/v1/") &&
    session &&
    !headers.has("x-zack-session")
  )
    headers.set("x-zack-session", session);
  try {
    const response = await fetch(`${url}${path}`, {
      ...init,
      headers,
      redirect: "error",
      signal: init?.signal
        ? AbortSignal.any([init.signal, AbortSignal.timeout(timeout)])
        : AbortSignal.timeout(timeout),
    });
    noteWait(url, path, response);
    if (api && response.ok && !(typeof auth === "object" && auth.skipUpdate))
      void noteVersion(url, response.headers.get("x-zack-version")).catch(
        () => undefined,
      );
    return response;
  } catch {
    throw new NetworkError(
      "Cannot reach Zack. Check ZACK_URL and your network, then run zack doctor.",
    );
  }
}

export async function responseData<T>(response: Response): Promise<T> {
  // A connection that breaks while the body streams is a network failure:
  // the write may have committed, so callers may repeat it with its key.
  let text: string;
  try {
    text = await response.text();
  } catch {
    throw new NetworkError(
      "The connection to Zack broke while reading the answer. Run the command again.",
    );
  }
  let result: Envelope<T> | null = null;
  try {
    result = JSON.parse(text);
  } catch {
    result = null;
  }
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

/**
 * One call, one idempotency key. When the connection fails before an answer
 * arrives, the call is sent once more with the same key if the server treats
 * it as safe to repeat (a read, or an operation that accepts idempotencyKey):
 * a create that already happened is then answered with its first result.
 */
export async function invoke(
  credentials: Credentials,
  name: string,
  input: unknown,
  via?: string,
  session?: string,
) {
  const key = randomUUID();
  const send = () =>
    request(credentials, operationPath(name), input, via, key, session);
  try {
    return await send();
  } catch (error) {
    credentials.signal?.throwIfAborted();
    if (!(error instanceof NetworkError)) throw error;
    const entry = (await getManifest(credentials).catch(() => [])).find(
      (op) => op.name === name,
    );
    const properties = (entry?.input as { properties?: object } | undefined)
      ?.properties;
    if (
      entry?.kind !== "read" &&
      !(properties && "idempotencyKey" in properties)
    )
      throw error;
    return send();
  }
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
    { signal: credentials.signal },
    credentials,
  );
  const manifest = await responseData<ManifestEntry[]>(response);
  if (!Array.isArray(manifest))
    throw new Error("Zack returned an invalid operation catalog.");
  const version = response.headers.get("x-zack-version");
  const fresh =
    cached?.version === version &&
    Date.now() - cached.at < staleAfter &&
    JSON.stringify(cached.manifest) === JSON.stringify(manifest);
  try {
    await saveJson(path, { at: Date.now(), version, manifest });
  } catch (error) {
    // Only a cache: a sandbox may keep the folder closed, the answer is here.
    const { code } = error as NodeJS.ErrnoException;
    if (code !== "EROFS" && code !== "EACCES" && code !== "EPERM") throw error;
  }
  return { manifest, version, fresh };
}

export async function uploadFile(credentials: Credentials, file: File) {
  const body = new FormData();
  body.set("file", file);
  const response = await fetchApi(
    credentials.url,
    "/api/v1/files",
    { method: "POST", body },
    credentials,
    fileTransferMs,
  );
  return responseData<{ id: string }>(response);
}
