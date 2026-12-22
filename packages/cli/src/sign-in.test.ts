import { spawn } from "node:child_process";
import {
  chmod,
  mkdir,
  mkdtemp,
  readFile,
  rm,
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
let onToken: ((spent: string) => Promise<Answer | undefined>) | undefined;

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
    if (path === "/api/auth/oauth2/token") {
      const spent =
        new URLSearchParams(Buffer.concat(chunks).toString()).get(
          "refresh_token",
        ) ?? "";
      answer =
        (await onToken?.(spent)) ?? (spent === current ? rotate() : refused);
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
            ? { kind: "agent", handle: "fixture" }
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
  const bin = join(home, "bin");
  await mkdir(bin);
  // A keychain slower than a hook or the setup allows for.
  await writeFile(
    join(bin, "secret-tool"),
    `#!/bin/sh
if [ "$1" = store ]; then sleep 1; cat > "${home}/chain"; else cat "${home}/chain"; fi
`,
  );
  await chmod(join(bin, "secret-tool"), 0o755);
  await signIn({}, { clientId: "client-1", store: "keychain" });
  await writeFile(
    join(home, "chain"),
    JSON.stringify({
      accessToken: "access-1",
      refreshToken: "refresh-1",
      expiresAt: 0,
    }),
  );
  vi.stubEnv("PATH", `${bin}:${process.env.PATH}`);
  vi.stubEnv("ZACK_KEYCHAIN", undefined);
  vi.stubEnv("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent");
  const { getCredentials } = await import("./client.ts");
  const budget = new AbortController();
  onToken = async () => {
    setTimeout(() => budget.abort(), 100);
    return rotate();
  };
  await getCredentials(budget.signal, null, Date.now() + 20_000);
  expect(JSON.parse(await readFile(join(home, "chain"), "utf8"))).toMatchObject(
    { refreshToken: "refresh-2" },
  );
  expect((await saved()).oauth).toEqual({
    clientId: "client-1",
    store: "keychain",
  });
}, 30_000);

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
  await mkdir(bin);
  await writeFile(
    join(bin, "secret-tool"),
    "#!/bin/sh\necho 'Cannot unlock the collection' >&2\nexit 1\n",
  );
  await chmod(join(bin, "secret-tool"), 0o755);
  vi.stubEnv("PATH", `${bin}:${process.env.PATH}`);
  await signIn({}, { clientId: "client-1", store: "keychain" });
  await expect(getCredentials()).rejects.toThrow(/keychain/);
  // Over SSH it stays locked: connecting again must still be possible.
  const { login } = await import("./connect.ts");
  await expect(login({ url: origin, wait: 0 })).rejects.toThrow(
    /refused to register/,
  );
}, 30_000);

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
