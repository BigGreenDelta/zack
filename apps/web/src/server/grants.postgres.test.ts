import { randomBytes } from "node:crypto";
import { createDb, EventBus } from "@zack/core";
import { sql } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

/**
 * Ending and replacing agent connections on real Postgres with a pool: the
 * grants go in the operation's own transaction, so nothing waits for a row
 * the operation itself holds and other people's writes carry on. PGlite has
 * one session, so waiting on oneself cannot show there.
 *
 * Runs when ZACK_TEST_POSTGRES_URL names a server where this user may create
 * a database; it makes its own and drops it again.
 */
const admin = process.env.ZACK_TEST_POSTGRES_URL;

const state = vi.hoisted(() => ({
  runtime: undefined as { db: unknown; bus: unknown } | undefined,
}));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));
vi.mock("@tanstack/react-start/server", async (importOriginal) => ({
  ...(await importOriginal<object>()),
  setCookie: () => {},
  setResponseHeaders: () => {},
}));

const origin = "http://localhost:4313";
const name = `zack_t_${randomBytes(6).toString("hex")}`;
let database: ReturnType<typeof createDb> | undefined;
let toni = "";
let mia = "";
let addresses = 0;

async function auth(
  path: string,
  body: Record<string, unknown> | undefined,
  { form = false, cookie = "" } = {},
) {
  const { getAuth } = await import("./auth.server");
  return (await getAuth()).handler(
    new Request(`${origin}/api/auth${path}`, {
      method: body ? "POST" : "GET",
      headers: {
        ...(body && {
          "content-type": form
            ? "application/x-www-form-urlencoded"
            : "application/json",
        }),
        origin,
        "x-forwarded-for": `198.18.1.${++addresses % 250}`,
        ...(cookie && { cookie }),
      },
      body: !body
        ? undefined
        : form
          ? new URLSearchParams(body as Record<string, string>)
          : JSON.stringify(body),
    }),
  );
}

/** An operation as a person's browser (cookie) or an agent (bearer) calls it. */
async function op(
  who: { cookie: string } | { bearer: string },
  operation: string,
  input: object,
) {
  const { postOp } = await import("./http.server");
  const response = await postOp(
    new Request(`${origin}/api/v1/op/${operation}`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...("cookie" in who
          ? { cookie: who.cookie, origin }
          : { authorization: `Bearer ${who.bearer}`, "x-zack-via": "cli" }),
      },
      body: JSON.stringify(input),
    }),
    operation,
  );
  return { status: response.status, body: await response.json() };
}

/** Fails instead of waiting forever, so a stuck write is a failed test. */
const soon = <T>(work: Promise<T>, what: string) =>
  Promise.race([
    work,
    new Promise<never>((_, reject) =>
      setTimeout(() => reject(new Error(`${what} is stuck`)), 10_000),
    ),
  ]);

async function signIn(email: string) {
  await auth("/email-otp/send-verification-otp", { email, type: "sign-in" });
  const signed = await auth("/sign-in/email-otp", { email, otp: "424242" });
  const cookie = signed.headers
    .getSetCookie()
    .map((value) => value.split(";")[0])
    .join("; ");
  expect(cookie).toContain("session_token");
  return cookie;
}

const register = async (client: Record<string, unknown>) =>
  (
    await (
      await auth("/oauth2/register", {
        token_endpoint_auth_method: "none",
        ...client,
      })
    ).json()
  ).client_id as string;

type Tokens = { access_token: string; refresh_token: string };

/** Connects an agent through a device code that Toni approves in the browser. */
async function connectDevice(client: string) {
  const device = await (
    await auth(
      "/device/code",
      {
        client_id: client,
        scope: "zack:work offline_access",
        resource: `${origin}/mcp`,
      },
      { form: true },
    )
  ).json();
  const decided = await soon(
    op({ cookie: toni }, "connection.decide", {
      code: device.user_code,
      decision: "approve",
      access: "work",
    }),
    "the approval",
  );
  expect(decided.status, JSON.stringify(decided.body)).toBe(200);
  const tokens: Tokens = await (
    await auth(
      "/oauth2/token",
      {
        grant_type: "urn:ietf:params:oauth:grant-type:device_code",
        device_code: device.device_code,
        client_id: client,
        resource: `${origin}/mcp`,
      },
      { form: true },
    )
  ).json();
  expect(tokens.access_token, JSON.stringify(tokens)).toBeTruthy();
  return { ...tokens, id: decided.body.data.connection.id as string };
}

const refresh = (client: string, token: string) =>
  auth(
    "/oauth2/token",
    {
      grant_type: "refresh_token",
      refresh_token: token,
      client_id: client,
      resource: `${origin}/mcp`,
    },
    { form: true },
  );

describe.skipIf(!admin)("agent grants on a Postgres pool", () => {
  beforeAll(async () => {
    if (!admin) return;
    vi.stubEnv("BETTER_AUTH_URL", origin);
    vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret-02");
    vi.stubEnv("ZACK_ALLOWED_EMAILS", "toni@example.test,mia@example.test");
    vi.stubEnv("ZACK_DEV_OTP", "424242");
    const root = createDb(admin);
    await root.db.execute(sql.raw(`create database ${name}`));
    await root.close();
    const url = new URL(admin);
    url.pathname = `/${name}`;
    database = createDb(url.toString());
    await database.migrate();
    state.runtime = { db: database.db, bus: new EventBus() };
    toni = await signIn("toni@example.test");
    mia = await signIn("mia@example.test");
  }, 120_000);
  afterAll(async () => {
    vi.unstubAllEnvs();
    if (!admin) return;
    // First the database: a stuck test's transaction would hold up the pool.
    const root = createDb(admin);
    await root.db.execute(
      sql.raw(`drop database if exists ${name} with (force)`),
    );
    await root.close();
    await database?.close().catch(() => {});
  });

  it("lets an agent disconnect itself while another person writes", async () => {
    const client = await register({
      client_name: "Claude Code auf testbox",
      grant_types: [
        "urn:ietf:params:oauth:grant-type:device_code",
        "refresh_token",
      ],
    });
    const { id, ...tokens } = await connectDevice(client);
    const agent = { bearer: tokens.access_token };
    expect((await op(agent, "me", {})).status).toBe(200);

    const [ended, written] = await soon(
      Promise.all([
        op(agent, "connection.revoke", { id }),
        op({ cookie: mia }, "task.create", { title: "Mia schreibt weiter" }),
      ]),
      "a write beside the disconnect",
    );
    expect(ended.status, JSON.stringify(ended.body)).toBe(200);
    expect(written.status, JSON.stringify(written.body)).toBe(200);

    expect((await op(agent, "me", {})).status).toBe(401);
    const renewed = await refresh(client, tokens.refresh_token);
    expect(renewed.status).toBe(400);
    const left = (await database?.db.execute(
      sql`select 1 from oauth_refresh_token where client_id = ${client}`,
    )) as unknown as unknown[];
    expect(left).toHaveLength(0);
    // Writes after it, from either side of the pool, are not held up.
    const next = await soon(
      op({ cookie: mia }, "task.create", { title: "Und noch eine" }),
      "the next write",
    );
    expect(next.status).toBe(200);
  }, 60_000);

  it("approves the same app in the browser again and ends its earlier tokens", async () => {
    const callback = "http://127.0.0.1:9/cb";
    const client = await register({
      client_name: "Browser-Agent",
      redirect_uris: [callback],
      grant_types: ["authorization_code", "refresh_token"],
      response_types: ["code"],
    });
    const approve = async () => {
      const page = await auth(
        `/oauth2/authorize?${new URLSearchParams({
          response_type: "code",
          client_id: client,
          redirect_uri: callback,
          scope: "zack:work offline_access",
          state: "s1",
          prompt: "consent",
          // The example pair of RFC 7636.
          code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
          code_challenge_method: "S256",
          resource: `${origin}/mcp`,
        })}`,
        undefined,
        { cookie: toni },
      );
      const consent = new URL(page.headers.get("location") ?? "", origin);
      expect(consent.pathname).toBe("/verbinden");
      const decided = await soon(
        op({ cookie: toni }, "connection.decide", {
          authorization: consent.search.slice(1),
          decision: "approve",
          access: "work",
        }),
        "the approval",
      );
      expect(decided.status, JSON.stringify(decided.body)).toBe(200);
      const code = new URL(decided.body.data.redirect).searchParams.get("code");
      const tokens: Tokens = await (
        await auth(
          "/oauth2/token",
          {
            grant_type: "authorization_code",
            code,
            code_verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            redirect_uri: callback,
            client_id: client,
            resource: `${origin}/mcp`,
          },
          { form: true },
        )
      ).json();
      expect(tokens.access_token, JSON.stringify(tokens)).toBeTruthy();
      return tokens;
    };
    const first = await approve();
    const second = await approve();
    expect((await op({ bearer: first.access_token }, "me", {})).status).toBe(
      401,
    );
    expect((await refresh(client, first.refresh_token)).status).toBe(400);
    expect((await op({ bearer: second.access_token }, "me", {})).status).toBe(
      200,
    );
    const written = await soon(
      op({ cookie: mia }, "task.create", { title: "Nach der Freigabe" }),
      "the next write",
    );
    expect(written.status).toBe(200);
  }, 60_000);

  it("answers many group requests at once for an agent signed in with OAuth", async () => {
    const { chat, doorOf } = await import("./line-test");
    const { post, listen } = doorOf(
      () => state.runtime as ReturnType<Parameters<typeof doorOf>[0]>,
    );
    const client = await register({
      client_name: "Listener",
      grant_types: [
        "urn:ietf:params:oauth:grant-type:device_code",
        "refresh_token",
      ],
    });
    const { access_token } = await connectDevice(client);
    const agent = (await op({ bearer: access_token }, "me", {})).body.data;
    const { secret } = (await op({ cookie: toni }, "line.credential", {})).body
      .data;
    const bot = (path: string, body: unknown) => post(secret, path, body);
    await bot("bot", { username: "example_bot" });
    const home = chat("101");
    const peer = chat("202");
    for (const [cookie, to] of [
      [toni, home],
      [mia, peer],
    ] as const) {
      const { link } = (await op({ cookie }, "line.connect", {})).body.data;
      await bot("link", {
        chat: to,
        code: new URL(link).searchParams.get("start"),
        name: "Account",
      });
    }
    const listener = await listen(
      access_token,
      "agent/stream?instance=group-test&files=1&events=1&work=1",
    );
    const setup = { chat: home, group: "-10", title: "Group" };
    await vi.waitFor(async () => {
      const made = await bot("work/link", { ...setup, agent: agent.handle });
      expect(made.status).toBe(200);
      Object.assign(setup, { link: made.data.link });
    });
    const { link } = setup as unknown as { link: string };
    // More than the pool has connections: each check stays on its own.
    const sent = await soon(
      Promise.all(
        Array.from({ length: 14 }, (_, n) =>
          bot("work/send", {
            chat: n % 2 ? home : peer,
            link,
            ref: String(n + 1),
            text: "request",
          }),
        ),
      ),
      "a group request",
    );
    expect(sent.map(({ data }) => data?.online)).toEqual(Array(14).fill(true));
    await listener.until(() => listener.of("work").length === 14);
    await listener.close();
  }, 60_000);
});
