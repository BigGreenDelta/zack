import { execFileSync, spawn } from "node:child_process";
import {
  chmod,
  mkdir,
  mkdtemp,
  readFile,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import { createServer, type Server } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

/**
 * A sign-in must survive everything a laptop does to it, and a dead one must
 * be quiet. The server here rotates refresh tokens as Zack's does: a token is
 * good once, and the answer that carries the next one can get lost.
 */
type Answer = { status: number; body: unknown; headers?: object };
let home: string;
let server: Server;
let origin: string;
let calls: string[] = [];
let current = "refresh-1";
let rotations = 1;
let onToken:
  | ((spent: string, attempt?: string) => Promise<Answer | undefined>)
  | undefined;
/** An access token as Zack issues them: it names its client. */
const jwt = (client: string, name: string) =>
  `e30.${Buffer.from(JSON.stringify({ azp: client })).toString("base64url")}.${name}`;
/** A keychain that keeps every account in a file of its own. */
async function fakeKeychain(store = "") {
  const bin = join(home, "bin");
  await mkdir(bin, { recursive: true });
  await writeFile(
    join(bin, "secret-tool"),
    `#!/bin/sh
for last; do :; done
file="${home}/chain-$(printf %s "$last" | tr -c 'a-z0-9' _)"
if [ "$1" = store ]; then ${store} cat > "$file"; elif [ -f "$file" ]; then cat "$file"; else exit 1; fi
`,
  );
  await chmod(join(bin, "secret-tool"), 0o755);
  vi.stubEnv("PATH", `${bin}:${process.env.PATH}`);
  vi.stubEnv("ZACK_KEYCHAIN", undefined);
  vi.stubEnv("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent");
}

const rotate = (): Answer => {
  current = `refresh-${++rotations}`;
  return {
    status: 200,
    body: {
      access_token: `access-${rotations}`,
      refresh_token: current,
      expires_in: 900,
    },
  };
};
const refused: Answer = { status: 400, body: { error: "invalid_grant" } };

beforeEach(async () => {
  home = await mkdtemp(join(tmpdir(), "zack-sign-in-"));
  calls = [];
  current = "refresh-1";
  rotations = 1;
  onToken = undefined;
  server = createServer(async (request, response) => {
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(chunk as Buffer);
    const path = new URL(request.url ?? "/", "http://localhost").pathname;
    calls.push(path);
    let answer: Answer;
    if (path === "/api/auth/oauth2/register")
      answer = { status: 201, body: { client_id: "new-client" } };
    else if (path === "/api/auth/device/code")
      answer = {
        status: 200,
        body: {
          device_code: "device",
          user_code: "ABCDEFGH",
          verification_uri: `${origin}/device`,
        },
      };
    else if (path === "/api/auth/oauth2/token") {
      const spent =
        new URLSearchParams(Buffer.concat(chunks).toString()).get(
          "refresh_token",
        ) ?? "";
      answer =
        (await onToken?.(
          spent,
          request.headers["x-zack-refresh-attempt"]?.toString(),
        )) ?? (spent === current ? rotate() : refused);
    } else if (request.headers.authorization !== `Bearer access-${rotations}`)
      answer = {
        status: 401,
        body: {
          ok: false,
          error: { code: "unauthorized", message: "Sign in." },
        },
      };
    else
      answer = {
        status: 200,
        body: {
          ok: true,
          data: path.endsWith("/me")
            ? { kind: "agent", handle: "fixture", connection: { id: "agent" } }
            : path.endsWith("/worker.queue")
              ? { tasks: [], waiting: [] }
              : path.endsWith("/ops")
                ? []
                : { state: "ready" },
        },
      };
    response.writeHead(answer.status, {
      "content-type": "application/json",
      ...answer.headers,
    });
    response.end(JSON.stringify(answer.body));
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("no port");
  origin = `http://127.0.0.1:${address.port}`;
  vi.stubEnv("HOME", home);
  vi.stubEnv("XDG_CONFIG_HOME", join(home, ".config"));
  vi.stubEnv("XDG_STATE_HOME", join(home, "state"));
  vi.stubEnv("ZACK_KEYCHAIN", "off");
  for (const name of [
    "ZACK_URL",
    "ZACK_TOKEN",
    "ZACK_TOKEN_FILE",
    "ZACK_PROFILE",
    "DBUS_SESSION_BUS_ADDRESS",
  ])
    vi.stubEnv(name, undefined);
  vi.resetModules();
});
afterEach(async () => {
  vi.unstubAllEnvs();
  server.closeAllConnections();
  await new Promise((done) => server.close(done));
  await rm(home, { recursive: true, force: true, maxRetries: 5 });
});

const profilePath = () => join(home, ".config/zack/config.json");
const saved = async () => JSON.parse(await readFile(profilePath(), "utf8"));
async function signIn(
  tokens: object = {},
  oauth: object = { clientId: "client-1", store: "file" },
) {
  await mkdir(join(home, ".config/zack"), { recursive: true });
  await writeFile(
    profilePath(),
    JSON.stringify({
      url: origin,
      oauth: {
        ...oauth,
        tokens: {
          accessToken: `access-${rotations}`,
          refreshToken: current,
          expiresAt: 0,
          ...tokens,
        },
      },
    }),
  );
}
const tokenCalls = () => calls.filter((path) => path.endsWith("/token")).length;
function zack(...args: string[]) {
  const child = spawn("bun", [join(__dirname, "main.ts"), ...args], {
    cwd: home,
    stdio: ["ignore", "pipe", "pipe"],
    env: {
      PATH: process.env.PATH,
      HOME: home,
      XDG_CONFIG_HOME: join(home, ".config"),
      XDG_STATE_HOME: join(home, "state"),
      ZACK_KEYCHAIN: "off",
      ZACK_TEST_HOME: process.env.ZACK_TEST_HOME,
      ZACK_RUNNER_CONTAINER: process.env.ZACK_RUNNER_CONTAINER,
    },
  });
  let out = "";
  const add = (chunk: Buffer) => {
    out += chunk;
  };
  child.stdout.on("data", add);
  child.stderr.on("data", add);
  const ended = new Promise<{ code: number | null; out: string }>((done) =>
    child.on("close", (code) => done({ code, out })),
  );
  return { child, ended, out: () => out };
}

it("stores a rotated token even when the command is stopped before the answer arrives", async () => {
  await signIn();
  const rotated = Promise.withResolvers<void>();
  const answer = Promise.withResolvers<void>();
  onToken = async () => {
    const next = rotate();
    rotated.resolve();
    await answer.promise;
    return next;
  };
  const { child, ended } = zack("auth", "status", "--json");
  await rotated.promise;
  // A harness ends its MCP bridge like this, launchd its runner.
  child.kill("SIGTERM");
  await sleep(300);
  answer.resolve();
  await ended;
  expect(child.signalCode).toBe("SIGTERM");
  expect((await saved()).oauth.tokens.refreshToken).toBe("refresh-2");
  onToken = undefined;
  expect((await zack("auth", "status", "--json").ended).code).toBe(0);
  expect(tokenCalls()).toBe(1);
}, 60_000);

it("keeps the keychain as the store when the caller's budget ends while it writes", async () => {
  if (process.platform !== "linux") return;
  // A keychain slower than a hook or the setup allows for.
  await fakeKeychain("sleep 1;");
  const { keychainSet } = await import("./keychain.ts");
  await signIn({}, { clientId: "client-1", store: "keychain" });
  // An entry of an older version: only its token says whose it is.
  await keychainSet(
    "default",
    JSON.stringify({
      accessToken: jwt("client-1", "old"),
      refreshToken: "refresh-1",
      expiresAt: 0,
    }),
  );
  const { getCredentials } = await import("./client.ts");
  const budget = new AbortController();
  onToken = async () => {
    setTimeout(() => budget.abort(), 100);
    return rotate();
  };
  await getCredentials(budget.signal, null, Date.now() + 20_000);
  const { oauthTokens, readProfile } = await import("./client.ts");
  expect(await oauthTokens(await readProfile())).toMatchObject({
    refreshToken: "refresh-2",
  });
  expect((await saved()).oauth).toEqual({
    clientId: "client-1",
    store: "keychain",
  });
}, 30_000);

it("proves with a saved id that it asks again for the answer it lost", async () => {
  await signIn();
  const { getCredentials } = await import("./client.ts");
  const seen: (string | undefined)[] = [];
  let kept: Answer | undefined;
  onToken = async (spent, attempt) => {
    // It is on disk before the server can have spent the token.
    if (spent === "refresh-1")
      expect((await saved()).oauth.attempt).toBe(attempt);
    seen.push(attempt);
    if (spent !== "refresh-1") return;
    if (kept) {
      // Days later: the repeated access token is over.
      const body = { ...(kept.body as object), expires_in: 0 };
      return { ...kept, body };
    }
    kept = rotate();
    return { status: 502, body: "lost on the way" };
  };
  await expect(getCredentials()).rejects.toThrow(/could not refresh/);
  expect(await getCredentials()).toMatchObject({ token: "access-3" });
  expect(seen[0]).toMatch(/^[\w-]{43}$/);
  expect(seen[1]).toBe(seen[0]);
  expect(seen[2]).not.toBe(seen[0]);
  const { oauth } = await saved();
  expect(oauth.attempt).toBeUndefined();
  expect(oauth.tokens.refreshToken).toBe("refresh-3");
}, 30_000);

it.skipIf(process.platform !== "linux")(
  "never pairs one server with the token of another while the sign-in switches",
  async () => {
    await fakeKeychain();
    const { getCredentials, storeTokens, withProfileLock, writeProfile } =
      await import("./client.ts");
    const hour = Date.now() + 3_600_000;
    const tokens = (name: string) => ({
      accessToken: `token-${name}`,
      refreshToken: name,
      expiresAt: hour,
    });
    const a = { url: "https://a.example.test" };
    const b = { url: "https://b.example.test" };
    await storeTokens(a, "client-a", tokens("a"));
    expect(await getCredentials()).toMatchObject({
      ...a,
      token: "token-a",
    });
    // The switch as storeTokens makes it, stopped between its two writes.
    const half = Promise.withResolvers<void>();
    const go = Promise.withResolvers<void>();
    const switching = withProfileLock(async () => {
      const next = await storeTokens(b, "client-b", tokens("b"));
      await writeProfile({
        ...a,
        oauth: { clientId: "client-a", store: "keychain" },
      });
      half.resolve();
      await go.promise;
      await writeProfile(next);
    });
    await half.promise;
    const reading = getCredentials();
    setTimeout(go.resolve, 300);
    expect(await reading).toMatchObject({ ...b, token: "token-b" });
    await switching;
  },
  30_000,
);

it("never marks a new approval as lost because the old token was refused", async () => {
  await signIn({ accessToken: "old", expiresAt: Date.now() + 600_000 });
  const { loseSignIn, readProfile, recheckSignIn, storeTokens } = await import(
    "./client.ts"
  );
  // Approved again while a loop still held the refused token.
  await storeTokens(await readProfile(), "client-2", {
    accessToken: "access-1",
    refreshToken: "refresh-1",
    expiresAt: Date.now() + 900_000,
  });
  expect(await loseSignIn("old")).toBe(false);
  expect(await loseSignIn(null)).toBe(false);
  expect(await recheckSignIn("old")).toBe(true);
  expect(calls).toEqual([]);
  expect((await saved()).oauth.lostAt).toBeUndefined();
  expect(await loseSignIn("access-1")).toBe(true);
}, 30_000);

it("cards an unanswered prompt and reports a session although the access token ran out", async () => {
  await signIn();
  const { reportHook, reportUnanswered } = await import("./hooks.ts");
  const { hookCredentials } = await import("./client.ts");
  const prompts: Parameters<typeof reportUnanswered>[0][] = [];
  const input = {
    hook_event_name: "PermissionRequest",
    session_id: "s-1",
    cwd: home,
    tool_name: "Bash",
  };
  await reportHook("claude", JSON.stringify(input), (_harness, prompt) =>
    prompts.push(prompt),
  );
  // The hook itself returns at once, without a call.
  expect(prompts).toHaveLength(1);
  expect(calls).toEqual([]);
  await reportUnanswered(prompts[0], { settle: 1, wait: 10, poll: 5 });
  expect(calls.at(-1)).toBe("/api/v1/op/request.prompt");

  // Any other hook has a process of its own renew the token, and waits.
  await signIn();
  const { execPath, argv } = process;
  const [, script] = argv;
  // From source the CLI runs in Bun, as in the tests above.
  process.execPath = execFileSync("sh", ["-c", "command -v bun"])
    .toString()
    .trim();
  process.argv[1] = join(__dirname, "main.ts");
  try {
    expect(await hookCredentials(AbortSignal.timeout(20_000))).toMatchObject({
      token: "access-3",
    });
  } finally {
    process.execPath = execPath;
    process.argv[1] = script;
  }
}, 60_000);

it("does not take a locked keychain, a rate limit or a proxy's page for a lost sign-in", async () => {
  await signIn();
  const { getCredentials, NetworkError, RetryLater } = await import(
    "./client.ts"
  );
  onToken = async () => ({
    status: 429,
    body: { message: "Too many requests." },
    headers: { "x-retry-after": "60" },
  });
  await expect(getCredentials()).rejects.toBeInstanceOf(NetworkError);
  // Asked to wait a minute: the next loop does not even ask.
  await expect(getCredentials()).rejects.toBeInstanceOf(RetryLater);
  expect(tokenCalls()).toBe(1);

  vi.useFakeTimers({ toFake: ["Date"], now: Date.now() + 61_000 });
  try {
    onToken = async () => ({ status: 403, body: "<html>Hotel WLAN</html>" });
    await expect(getCredentials()).rejects.toBeInstanceOf(NetworkError);
    expect((await saved()).oauth.lostAt).toBeUndefined();
    onToken = undefined;
    expect(await getCredentials()).toMatchObject({ token: "access-2" });
  } finally {
    vi.useRealTimers();
  }

  if (process.platform !== "linux") return;
  const bin = join(home, "bin");
  await mkdir(bin, { recursive: true });
  await writeFile(
    join(bin, "secret-tool"),
    "#!/bin/sh\necho 'Cannot unlock the collection' >&2\nexit 1\n",
  );
  await chmod(join(bin, "secret-tool"), 0o755);
  vi.stubEnv("PATH", `${bin}:${process.env.PATH}`);
  await signIn({}, { clientId: "client-1", store: "keychain" });
  await expect(getCredentials()).rejects.toThrow(/keychain/);
  const before = await saved();
  const { login } = await import("./connect.ts");
  await expect(login({ url: origin, wait: 0 })).rejects.toThrow(
    /keychain is locked/,
  );
  const { loseSignIn } = await import("./client.ts");
  await expect(loseSignIn(null)).rejects.toThrow(/keychain is locked/);
  expect(await saved()).toEqual(before);
}, 30_000);

const linux = it.runIf(process.platform === "linux");

linux.each(["logout", "login --token", "connect --new", "revoked"])(
  "allows %s when the keychain entry is gone",
  async (action) => {
    await fakeKeychain();
    await signIn(
      {},
      {
        clientId: "client-1",
        store: "keychain",
        lostAt: action === "revoked" ? new Date().toISOString() : undefined,
      },
    );
    const { logout, saveCredentials } = await import("./client.ts");
    if (action === "logout") {
      await logout();
      expect(await saved()).toEqual({ url: origin });
    } else if (action === "login --token") {
      await saveCredentials({ url: origin, token: "replacement" });
      expect(await saved()).toEqual({ url: origin, token: "replacement" });
    } else {
      const { login } = await import("./connect.ts");
      const restart = action === "connect --new";
      expect(await login({ url: origin, wait: 0, restart })).toMatchObject({
        state: "pending",
        code: "ABCDEFGH",
      });
    }
  },
);

linux.each(["disabled", "no bus", "locked during refresh"])(
  "saves rotated tokens in the profile when the keychain is %s",
  async (reason) => {
    await fakeKeychain();
    const { storeTokens, getCredentials } = await import("./client.ts");
    await storeTokens({ url: origin }, "client-1", {
      accessToken: "access-1",
      refreshToken: current,
      expiresAt: 0,
    });
    expect((await saved()).oauth.store).toBe("keychain");
    if (reason === "disabled") vi.stubEnv("ZACK_KEYCHAIN", "off");
    else if (reason === "no bus")
      vi.stubEnv("DBUS_SESSION_BUS_ADDRESS", undefined);
    else
      onToken = async () => {
        await fakeKeychain("exit 1;");
        return rotate();
      };
    expect(await getCredentials()).toMatchObject({ token: "access-2" });
    expect((await saved()).oauth).toMatchObject({
      store: "file",
      tokens: { refreshToken: "refresh-2" },
    });
    expect((await stat(profilePath())).mode & 0o777).toBe(0o600);
    expect(await getCredentials()).toMatchObject({ token: "access-2" });
    expect(tokenCalls()).toBe(1);
  },
);

linux(
  "keeps an approval when the keychain stops accepting writes",
  async () => {
    await fakeKeychain();
    const { storeTokens } = await import("./client.ts");
    await storeTokens({ url: origin }, "client-1", {
      accessToken: "access-1",
      refreshToken: current,
      expiresAt: Date.now() + 600_000,
    });
    const { login } = await import("./connect.ts");
    await login({ url: origin, wait: 0, restart: true });
    onToken = async () => {
      await fakeKeychain("exit 1;");
      return rotate();
    };
    expect(
      await login({ url: origin, wait: 10, resume: "ABCDEFGH" }),
    ).toMatchObject({
      state: "approved",
    });
    expect((await saved()).oauth).toMatchObject({
      clientId: "new-client",
      store: "file",
      tokens: { refreshToken: "refresh-2" },
    });
  },
);

it("asks with a refused sign-in once, and never again until a new approval", async () => {
  await signIn({ refreshToken: "spent-long-ago" });
  const { getCredentials, readProfile, storeTokens } = await import(
    "./client.ts"
  );
  for (let n = 0; n < 3; n++)
    await expect(getCredentials()).rejects.toMatchObject({
      code: "unauthorized",
      hint: expect.stringContaining("zack connect"),
    });
  expect(tokenCalls()).toBe(1);
  const doctor = await zack("doctor").ended;
  expect(doctor.out).toContain("no longer connected to Zack");
  expect(doctor.out).toContain("zack connect");
  expect(tokenCalls()).toBe(1);

  await storeTokens(await readProfile(), "client-2", {
    accessToken: "access-1",
    refreshToken: "refresh-1",
    expiresAt: Date.now() + 900_000,
  });
  expect(await getCredentials()).toMatchObject({ token: "access-1" });
}, 60_000);

it("renews the access token within a command that outlives it", async () => {
  await signIn({ expiresAt: Date.now() + 120_000 });
  const { getCredentials, invoke } = await import("./client.ts");
  const credentials = await getCredentials();
  if (!credentials) throw new Error("not signed in");
  await invoke(credentials, "me", {});
  vi.useFakeTimers({ toFake: ["Date"], now: Date.now() + 100_000 });
  try {
    await invoke(credentials, "me", {});
  } finally {
    vi.useRealTimers();
  }
  expect(tokenCalls()).toBe(1);
}, 30_000);

it("keeps a chat listener with a dead sign-in quiet, and lets it listen again after a new one", async () => {
  await signIn({ refreshToken: "dead" });
  const listener = zack("chat", "listen", "--json");
  try {
    await vi.waitFor(
      () => expect(listener.out()).toContain("no longer connected"),
      { timeout: 30_000 },
    );
    expect(calls).toEqual(["/api/auth/oauth2/token"]);
    await signIn(
      { expiresAt: Date.now() + 900_000 },
      { clientId: "client-2", store: "file" },
    );
    await vi.waitFor(() => expect(calls).toContain("/api/v1/relay/stream"), {
      timeout: 15_000,
    });
  } finally {
    listener.child.kill("SIGTERM");
  }
  await listener.ended;
}, 60_000);

it.each(["an expired token", "a token the server revoked"])(
  "keeps a runner with a dead sign-in (%s) quiet, and lets it work again after a new one",
  async (what) => {
    // The person disconnected it, or its family ended: no refresh works.
    await signIn({
      refreshToken: "dead",
      ...(what.includes("revoked") && {
        accessToken: "revoked",
        expiresAt: Date.now() + 600_000,
      }),
    });
    const runner = zack("runner", "start");
    try {
      await vi.waitFor(
        async () => expect((await saved()).oauth.lostAt).toBeTruthy(),
        { timeout: 20_000 },
      );
      await vi.waitFor(() => expect(runner.out()).toContain("waits"), {
        timeout: 10_000,
      });
      expect(tokenCalls()).toBe(1);
      const quietSince = calls.length;
      await sleep(7_000);
      expect(calls.length).toBe(quietSince);
      expect(runner.child.exitCode).toBeNull();
      const status = await readFile(
        join(home, "state/zack/runner/default/status.json"),
        "utf8",
      );
      expect(JSON.parse(status).state).toBe("signed_out");
      expect(status).not.toMatch(/dead|revoked|access-/);

      // The person connects this profile again; nobody restarts the runner.
      await signIn(
        { expiresAt: Date.now() + 900_000 },
        { clientId: "client-2", store: "file" },
      );
      await vi.waitFor(
        () =>
          expect(
            calls.slice(quietSince).some((p) => p.endsWith("/worker.pulse")),
          ).toBe(true),
        { timeout: 15_000 },
      );
    } finally {
      runner.child.kill("SIGTERM");
    }
    expect((await runner.ended).code).toBe(0);
  },
  90_000,
);
