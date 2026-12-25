import { execFileSync, spawn } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer, type Server } from "node:http";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { callOp, EventBus } from "@zack/core";
import { createTestDb } from "@zack/core/testing";
import { afterAll, beforeAll, beforeEach, expect, vi } from "vitest";

/**
 * The owner's rule for connecting: one pasted prompt, then nothing. This
 * runs the real CLI with an empty HOME, no terminal and stdin closed against
 * a real server (Better Auth on PGlite) and counts what the output asks a
 * person to do. A prompt for input would hit end-of-file and fail.
 */
export const state = {
  runtime: undefined as { db: unknown; bus: unknown } | undefined,
  tokenDelay: 0,
  tokenPollAt: 0,
  lostToken: false,
  onPrime: undefined as (() => Promise<void>) | undefined,
  beforeRoute: undefined as
    | ((path: string, request: Request) => Promise<void>)
    | undefined,
};
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

vi.mock("./code-worker.server", async () => {
  const { executeCode } = await import(
    "../../../../packages/core/src/code/sandbox.ts"
  );
  return { executeInWorker: executeCode };
});

export type Db = Awaited<ReturnType<typeof createTestDb>>["db"];
export let database: Awaited<ReturnType<typeof createTestDb>>;
let server: Server;
export let origin = "";
export let cookie = "";
export let home = "";
let sourceAddress = 0;
export const cliRoot = resolve(__dirname, "../../../../packages/cli");
export let cli = join(cliRoot, "src/main.ts");
export let cliRuntime = "bun";
let cliPath = process.env.PATH;
let preload: string[] = [];

// Independent CLI scenarios each have their own fictional network address.
beforeEach(() => {
  sourceAddress++;
});

/** PGlite has one connection: Better Auth's queries join an open transaction. */
function shared(db: Db): Db {
  let open: Db | undefined;
  return new Proxy(db, {
    get(target, key) {
      if (key === "transaction" && !open)
        return (run: (tx: Db) => Promise<unknown>) =>
          target.transaction(async (tx) => {
            open = tx as unknown as Db;
            try {
              return await run(open);
            } finally {
              open = undefined;
            }
          });
      const source = open ?? target;
      const value = Reflect.get(source, key);
      return typeof value === "function" ? value.bind(source) : value;
    },
  });
}

/** The few routes `zack connect` uses, served by the app's own handlers. */
async function route(request: Request): Promise<Response> {
  const http = await import("./http.server");
  const path = new URL(request.url).pathname;
  await state.beforeRoute?.(path, request);
  if (path === "/api/auth/oauth2/token" && state.tokenDelay) {
    state.tokenPollAt = Date.now();
    await new Promise((resolve) => setTimeout(resolve, state.tokenDelay));
  }
  if (path.startsWith("/api/auth/")) {
    const response = await http.authRequest(request);
    if (path === "/api/auth/oauth2/token" && state.lostToken && response.ok)
      return new Response(null, { status: 502 });
    return response;
  }
  if (path === "/api/v1/op/prime" && state.onPrime) await state.onPrime();
  if (process.env.ZACK_REAL_HARNESS_TEST === "1" && path.startsWith("/cli/"))
    return (await import("./cli.server")).cliArtifact(path.slice(5));
  if (path === "/api/v1/pair") return http.pair(request);
  if (path === "/api/v1/ops") return http.getOps(request);
  if (path.startsWith("/api/v1/op/"))
    return http.postOp(request, path.slice("/api/v1/op/".length));
  if (path === "/mcp/code") return http.mcp(request, false, true);
  if (path.startsWith("/a/")) return http.agentLink(request, path.slice(3));
  if (path.startsWith("/skills/zack/"))
    return http.skill(path.slice("/skills/zack/".length));
  return new Response("Not found", { status: 404 });
}

beforeAll(async () => {
  server = createServer(async (incoming, outgoing) => {
    const chunks: Buffer[] = [];
    for await (const chunk of incoming) chunks.push(chunk as Buffer);
    const body = Buffer.concat(chunks);
    const headers = new Headers();
    for (const [key, value] of Object.entries(incoming.headers))
      if (typeof value === "string") headers.set(key, value);
    headers.set("x-forwarded-for", `192.0.2.${sourceAddress}`);
    const response = await route(
      new Request(`${origin}${incoming.url}`, {
        method: incoming.method,
        headers,
        body: body.length ? body : undefined,
      }),
    ).catch((error) => new Response(String(error), { status: 500 }));
    outgoing.writeHead(
      response.status,
      Object.fromEntries(response.headers.entries()),
    );
    outgoing.end(Buffer.from(await response.arrayBuffer()));
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("no port");
  origin = `http://127.0.0.1:${address.port}`;
  vi.stubEnv("BETTER_AUTH_URL", origin);
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret-00");
  vi.stubEnv("ZACK_ALLOWED_EMAILS", "toni@example.test");
  vi.stubEnv("ZACK_DEV_OTP", "424242");
  database = await createTestDb();
  state.runtime = { db: shared(database.db), bus: new EventBus() };
  const { getAuth } = await import("./auth.server");
  const post = (path: string, body: object) =>
    getAuth().then((auth) =>
      auth.handler(
        new Request(`${origin}/api/auth${path}`, {
          method: "POST",
          headers: { "content-type": "application/json", origin },
          body: JSON.stringify(body),
        }),
      ),
    );
  await post("/email-otp/send-verification-otp", {
    email: "toni@example.test",
    type: "sign-in",
  });
  const signIn = await post("/sign-in/email-otp", {
    email: "toni@example.test",
    otp: "424242",
  });
  cookie = signIn.headers
    .getSetCookie()
    .map((value) => value.split(";")[0])
    .join("; ");
  home = await mkdtemp(join(tmpdir(), "zack-paste-"));
  if (process.env.ZACK_REAL_HARNESS_TEST === "1") {
    // Exercise the shipped entry point. Source startup on a loaded host can
    // exhaust an interactive hook's deadline before its registration starts.
    execFileSync("bun", [join(cliRoot, "build.ts")], {
      cwd: home,
      env: {
        PATH: process.env.PATH,
        HOME: home,
        XDG_CONFIG_HOME: join(home, ".config"),
        XDG_RUNTIME_DIR: join(home, "run"),
      },
    });
    const manifest = JSON.parse(
      await readFile(join(cliRoot, "dist/manifest.json"), "utf8"),
    );
    const bin = join(home, ".local/bin");
    await mkdir(bin, { recursive: true });
    cli = join(bin, "zack");
    await writeFile(
      cli,
      await readFile(join(cliRoot, "dist", basename(manifest.bundle))),
      { mode: 0o755 },
    );
    cliRuntime = "node";
  } else {
    const bin = join(home, "harness-stubs");
    await mkdir(bin);
    for (const name of ["codex", "claude", "gemini", "agent", "agy", "t3"]) {
      await writeFile(
        join(bin, process.platform === "win32" ? name + ".cmd" : name),
        process.platform === "win32" ? "@exit /b 1" : "#!/bin/sh\nexit 1\n",
        { mode: 0o700 },
      );
    }
    cliPath =
      bin + (process.platform === "win32" ? ";" : ":") + process.env.PATH;
    const isolate = join(home, "isolate-parent.js");
    await writeFile(
      isolate,
      'Object.defineProperty(process, "ppid", { value: 1 });',
    );
    preload = ["--preload", isolate];
  }
}, 120_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await new Promise((done) => server?.close(done));
  await database?.close();
  if (home) await removed(home);
});

/** A command's background process may still write there: tries again. */
const removed = (path: string) =>
  rm(path, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
/** Signs every profile out, as on a new computer. */
export const removeConfig = () => removed(join(home, ".config"));

/** Toni requests a preapproved code through the legacy operation. */
export async function copyPrompt() {
  const { sessionIdentity } = await import("./auth.server");
  const actor = (await sessionIdentity(new Headers({ cookie }), false))?.actor;
  if (!actor) throw new Error("no session");
  return callOp(
    { db: state.runtime?.db as Db, actor, via: "ui", now: new Date(), origin },
    "connection.pair",
    {},
  );
}

/**
 * The command the playbook at the prompt's link tells a shell agent to run:
 * the code from the prompt goes into the environment, not the arguments.
 */
export async function playbookCommand(link: string) {
  const text = await (await fetch(link)).text();
  const command =
    /ZACK_PAIRING_CODE=<CODE> ~\/\.local\/bin\/zack connect (--url \S+)$/m.exec(
      text,
    );
  if (!command) throw new Error(`No command in playbook:\n${text}`);
  return command[1].split(" ");
}

export function zack(
  args: string[],
  extra: Record<string, string> = {},
  input?: object,
) {
  return new Promise<{ code: number | null; out: string }>((done) => {
    const child = spawn(cliRuntime, [...preload, cli, ...args], {
      // An empty home, no terminal, nothing to read from: like an agent.
      // Started in that home, Bun finds no developer's .env to load.
      cwd: home,
      stdio: ["pipe", "pipe", "pipe"],
      env: {
        PATH: cliPath,
        HOME: home,
        XDG_CONFIG_HOME: join(home, ".config"),
        ZACK_KEYCHAIN: "off",
        ZACK_RUNNER_CONTAINER: process.env.ZACK_RUNNER_CONTAINER,
        ZACK_TEST_HOME: process.env.ZACK_TEST_HOME,
        ZACK_REAL_HARNESS_TEST: process.env.ZACK_REAL_HARNESS_TEST,
        ...extra,
      },
    });
    if (args[0] === "mcp" && input) {
      // A stdio client keeps the transport open until its call returns.
      child.stdout.once("data", () => child.stdin.end());
      child.stdin.write(`${JSON.stringify(input)}\n`);
    } else child.stdin.end(input ? JSON.stringify(input) : undefined);
    let out = "";
    child.stdout.on("data", (chunk) => {
      out += chunk;
    });
    child.stderr.on("data", (chunk) => {
      out += chunk;
    });
    child.on("close", (code) => done({ code, out }));
  });
}

/** What the output asks a person to do: approve, open, send, type. */
const askPatterns = [
  /NOT CONNECTED/,
  /Send your human/i,
  /Bitte bestätige/,
  /Open this link/i,
  /Enter .*token/i,
  /password/i,
];
export const humanSteps = (out: string) =>
  askPatterns.filter((pattern) => pattern.test(out)).length;

export const decide = (code: string) =>
  fetch(`${origin}/api/v1/op/connection.decide`, {
    method: "POST",
    headers: { "content-type": "application/json", cookie, origin },
    body: JSON.stringify({ code, decision: "approve" }),
  });
export async function startApproval(
  profile: string,
  start = "--begin",
  ...extra: string[]
) {
  const result = await zack([
    "--profile",
    profile,
    "connect",
    "--url",
    origin,
    start,
    "--wait",
    "0",
    "--json",
    ...extra,
  ]);
  expect(result.code, result.out).toBe(10);
  const { data, next } = resultBody(result.out);
  expect(next).toEqual([
    `zack --profile ${profile} connect --url "${origin}" --resume ${data.code}`,
  ]);
  expect(new URL(data.link).searchParams.get("user_code")).toBe(data.code);
  return data.code as string;
}
export const resume = (profile: string, code: string, wait = "0") =>
  zack(
    [
      "--profile",
      profile,
      "connect",
      "--url",
      origin,
      "--resume",
      code,
      "--wait",
      wait,
      "--json",
    ],
    { ZACK_URL: "https://other.example.test" },
  );
export const finish = (
  profile: string,
  code: string,
  extra: Record<string, string> = {},
) =>
  zack(
    [
      "--profile",
      profile,
      "connect",
      "--url",
      origin,
      "--finish",
      code,
      "--json",
    ],
    { ZACK_URL: "https://other.example.test", ...extra },
  );
export async function waitForCode(profile: string, code: string) {
  const result = await resume(profile, code);
  return result.code === 10 && resultBody(result.out)?.data.state === "approved"
    ? finish(profile, code)
    : result;
}

export function resultBody(out: string) {
  return JSON.parse(
    out
      .trim()
      .split("\n")
      .findLast((line) => line.startsWith("{")) ?? "null",
  );
}

export const profilePath = (name: string) =>
  join(home, ".config", "zack", `profile-${name}.json`);
export async function profileData(name: string) {
  return JSON.parse(await readFile(profilePath(name), "utf8"));
}

export function agentOp(
  op: string,
  headers: Record<string, string>,
  input: unknown = {},
) {
  return fetch(`${origin}/api/v1/op/${op}`, {
    method: "POST",
    headers: { "content-type": "application/json", ...headers },
    body: JSON.stringify(input),
  });
}

export async function deviceClient(clientName: string, softwareId?: string) {
  const response = await fetch(`${origin}/api/auth/oauth2/register`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      client_name: clientName,
      software_id: softwareId,
      grant_types: [
        "urn:ietf:params:oauth:grant-type:device_code",
        "refresh_token",
      ],
      token_endpoint_auth_method: "none",
    }),
  });
  expect(response.status).toBe(201);
  return (await response.json()).client_id as string;
}

export const startDevice = (
  clientId: string,
  bearer?: string,
  resource = true,
  scope = "zack:read",
) =>
  fetch(`${origin}/api/auth/device/code`, {
    method: "POST",
    headers: {
      "x-zack-device-installation": "1",
      ...(bearer ? { authorization: `Bearer ${bearer}` } : {}),
    },
    body: new URLSearchParams({
      client_id: clientId,
      scope: `${scope} offline_access`,
      ...(resource ? { resource: `${origin}/mcp` } : {}),
    }),
  });

export const redeemDevice = (clientId: string, code: string, resource = true) =>
  fetch(`${origin}/api/auth/oauth2/token`, {
    method: "POST",
    body: new URLSearchParams({
      grant_type: "urn:ietf:params:oauth:grant-type:device_code",
      device_code: code,
      client_id: clientId,
      ...(resource ? { resource: `${origin}/mcp` } : {}),
    }),
  });

export async function approveDevice(code: string, agent?: string) {
  const response = await agentOp(
    "connection.decide",
    { cookie, origin },
    { code, decision: "approve", agent },
  );
  expect(response.ok).toBe(true);
  return (await response.json()).data.agent.handle as string;
}

export async function issueDevice(
  clientId: string,
  previous?: string,
  scope?: string,
) {
  const response = await startDevice(clientId, undefined, true, scope);
  expect(response.ok).toBe(true);
  const grant = await response.json();
  const agent = await approveDevice(grant.user_code, previous);
  const issued = await redeemDevice(clientId, grant.device_code);
  expect(issued.status).toBe(200);
  const { access_token } = await issued.json();
  return { bearer: access_token as string, agent };
}
