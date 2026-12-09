import { EventBus, schema } from "@zack/core";
import { createTestDb } from "@zack/core/testing";
import { afterAll, beforeAll, expect, it, vi } from "vitest";

/**
 * Who may pair and approve an agent: the signed-in app only. That is the web
 * app on its browser session, or the desktop app on the app session it mints
 * from one (token.app-session). A token a person created and handed out and
 * every agent token stay refused. Real Better Auth on PGlite, real requests
 * through the app's own handlers.
 */
const state = vi.hoisted(() => ({
  runtime: undefined as { db: unknown; bus: unknown } | undefined,
}));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

type Db = Awaited<ReturnType<typeof createTestDb>>["db"];
const origin = "http://localhost:4311";
let database: Awaited<ReturnType<typeof createTestDb>>;
let cookie = "";
let addresses = 0;

/**
 * Transactions begun on the pool while an operation held its write
 * transaction. In production each runs on another connection, and a write
 * transaction there waits for ever for the write lock the operation holds.
 */
let pooled = 0;

/** PGlite has one connection: Better Auth's queries join an open transaction. */
function shared(db: Db): Db {
  let open: Db | undefined;
  return new Proxy(db, {
    get(target, key) {
      if (key === "transaction" && open) pooled++;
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

async function auth(
  path: string,
  body: Record<string, unknown>,
  form = false,
): Promise<Response> {
  const { getAuth } = await import("./auth.server");
  return (await getAuth()).handler(
    new Request(`${origin}/api/auth${path}`, {
      method: "POST",
      headers: {
        "content-type": form
          ? "application/x-www-form-urlencoded"
          : "application/json",
        origin,
        // Each request from its own address: these endpoints are rate-limited.
        "x-forwarded-for": `192.0.2.${++addresses}`,
      },
      body: form
        ? new URLSearchParams(body as Record<string, string>)
        : JSON.stringify(body),
    }),
  );
}

type Credential = { cookie: string } | { bearer: string };
const headersFor = (credential: Credential): Record<string, string> =>
  "cookie" in credential
    ? { cookie: credential.cookie }
    : { authorization: `Bearer ${credential.bearer}` };

/** One operation over HTTP, as the web app, the desktop app or an agent sends it. */
async function op(credential: Credential, name: string, input: object = {}) {
  const { postOp } = await import("./http.server");
  const response = await postOp(
    new Request(`${origin}/api/v1/op/${name}`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...headersFor(credential),
      },
      body: JSON.stringify(input),
    }),
    name,
  );
  const envelope = await response.json();
  return {
    status: response.status,
    body: envelope.ok ? envelope.data : envelope,
  };
}

const browser = () => ({ cookie });

/** The desktop app's sign-in: the email code, then an app session. */
async function appSession(device = "testbox") {
  const made = await op(browser(), "token.app-session", { device });
  expect(made.status, JSON.stringify(made.body)).toBe(200);
  return made.body as { id: string; token: string; name: string };
}

/** An agent asks to connect (`zack connect`): a device request to approve. */
async function deviceRequest(name: string) {
  const registered = await (
    await auth("/oauth2/register", {
      client_name: name,
      grant_types: ["urn:ietf:params:oauth:grant-type:device_code"],
      token_endpoint_auth_method: "none",
    })
  ).json();
  const device = await (
    await auth(
      "/device/code",
      {
        client_id: registered.client_id,
        scope: "zack:work offline_access",
        resource: `${origin}/mcp`,
      },
      true,
    )
  ).json();
  expect(device.user_code, JSON.stringify(device)).toBeTruthy();
  return {
    client: registered.client_id as string,
    userCode: device.user_code as string,
    deviceCode: device.device_code as string,
  };
}

beforeAll(async () => {
  vi.stubEnv("BETTER_AUTH_URL", origin);
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret-00");
  vi.stubEnv("ZACK_ALLOWED_EMAILS", "owner@example.test");
  vi.stubEnv("ZACK_DEV_OTP", "424242");
  database = await createTestDb();
  state.runtime = { db: shared(database.db), bus: new EventBus() };
  await auth("/email-otp/send-verification-otp", {
    email: "owner@example.test",
    type: "sign-in",
  });
  const signIn = await auth("/sign-in/email-otp", {
    email: "owner@example.test",
    otp: "424242",
  });
  cookie = signIn.headers
    .getSetCookie()
    .map((value) => value.split(";")[0])
    .join("; ");
  expect(cookie).toContain("session_token");
}, 60_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await database?.close();
});

/** The three operations, each with an input it would accept from the app. */
const gated = async () => {
  const pending = await deviceRequest("Gate-Agent auf testbox");
  return [
    ["connection.pair", {}],
    ["connection.request", { code: pending.userCode }],
    ["connection.decide", { code: pending.userCode, decision: "decline" }],
  ] as const;
};

it("refuses a token a person created for every browser-only operation", async () => {
  const personal = await op(browser(), "token.create", { name: "Skript" });
  expect(personal.status).toBe(200);
  expect(personal.body.appSession).toBe(false);
  for (const [name, input] of await gated()) {
    const refused = await op({ bearer: personal.body.token }, name, input);
    expect(refused.status, name).toBe(403);
    expect(refused.body.error.code, name).toBe("forbidden");
  }
});

it("refuses an agent's token for every browser-only operation", async () => {
  const agent = await op(browser(), "agent.create", { handle: "gatebot" });
  expect(agent.status, JSON.stringify(agent.body)).toBe(200);
  const token = await op(browser(), "token.create", {
    name: "Agent",
    actor: "gatebot",
  });
  expect(token.status).toBe(200);
  for (const [name, input] of await gated()) {
    const refused = await op({ bearer: token.body.token }, name, input);
    expect(refused.status, name).toBe(403);
    expect(refused.body.error.code, name).toBe("forbidden");
  }
});

it("lets the app session pair, review and approve an agent like the web app", async () => {
  const app = await appSession();
  const sessions = async () =>
    (await database.db.select().from(schema.session)).length;
  const before = await sessions();

  const paired = await op({ bearer: app.token }, "connection.pair");
  expect(paired.status, JSON.stringify(paired.body)).toBe(200);
  expect(paired.body.code).toMatch(/^zp_/);
  expect(paired.body.prompt).toContain(`${origin}/a/pair`);

  const pending = await deviceRequest("Claude Code auf appbox");
  const request = await op({ bearer: app.token }, "connection.request", {
    code: pending.userCode,
  });
  expect(request.status, JSON.stringify(request.body)).toBe(200);
  expect(request.body.clientName).toBe("Claude Code auf appbox");

  pooled = 0;
  const decided = await op({ bearer: app.token }, "connection.decide", {
    code: pending.userCode,
    decision: "approve",
    name: "Appbot",
    access: "work",
    days: 30,
  });
  expect(decided.status, JSON.stringify(decided.body)).toBe(200);
  // The approval's own session takes no second write transaction: on a
  // pool it would wait for the decision's write lock and never return.
  expect(pooled).toBe(0);
  // Better Auth honours the approval: the agent gets its tokens.
  const issued = await (
    await auth(
      "/oauth2/token",
      {
        grant_type: "urn:ietf:params:oauth:grant-type:device_code",
        device_code: pending.deviceCode,
        client_id: pending.client,
        resource: `${origin}/mcp`,
      },
      true,
    )
  ).json();
  expect(issued.access_token, JSON.stringify(issued)).toBeTruthy();
  const listed = await op({ bearer: app.token }, "connection.list");
  expect(
    listed.body.some(
      (row: { client: string; access: string }) =>
        row.client === "Claude Code auf appbox" && row.access === "work",
    ),
  ).toBe(true);
  // The session each approval call held on the server is gone again.
  expect(await sessions()).toBe(before);

  const declined = await deviceRequest("Codex auf appbox");
  expect(
    (
      await op({ bearer: app.token }, "connection.request", {
        code: declined.userCode,
      })
    ).status,
  ).toBe(200);
  expect(
    (
      await op({ bearer: app.token }, "connection.decide", {
        code: declined.userCode,
        decision: "decline",
      })
    ).status,
  ).toBe(200);
});

it("lists the browser-only operations to the app session and nobody else's token", async () => {
  const { getOps } = await import("./http.server");
  const catalog = async (credential: Credential) =>
    (
      (
        await (
          await getOps(
            new Request(`${origin}/api/v1/ops?prefix=connection.`, {
              headers: headersFor(credential),
            }),
          )
        ).json()
      ).data as { name: string }[]
    ).map((entry) => entry.name);
  const app = await appSession("catalogbox");
  const personal = await op(browser(), "token.create", { name: "Katalog" });
  expect(await catalog({ bearer: app.token })).toContain("connection.pair");
  expect(await catalog({ bearer: personal.body.token })).not.toContain(
    "connection.pair",
  );
});

it("gives the app session the connect prompt", async () => {
  const { onboardingPrompt } = await import("./http.server");
  const app = await appSession("promptbox");
  const response = await onboardingPrompt(
    new Request(`${origin}/api/v1/onboarding.prompt`, {
      headers: { authorization: `Bearer ${app.token}` },
    }),
  );
  expect(response.status).toBe(200);
  const body = (await response.json()).data;
  expect(body.link).toBe(`${origin}/a`);
  expect(body.prompt).toContain(origin);
});

it("mints an app session only from a browser session, never with a token", async () => {
  const app = await appSession("mintbox");
  expect(app.name).toBe("Desktop-App · mintbox");
  const personal = await op(browser(), "token.create", { name: "Mint" });
  for (const bearer of [app.token, personal.body.token]) {
    const refused = await op({ bearer }, "token.app-session", {
      device: "elsewhere",
    });
    expect(refused.status).toBe(403);
    expect(refused.body.error.code).toBe("forbidden");
  }
  // It shows in the token list as the desktop app on that device.
  const listed = await op(browser(), "token.list");
  expect(listed.body).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        name: "Desktop-App · mintbox",
        appSession: true,
      }),
    ]),
  );
});

it("never produces an app session from the token screen", async () => {
  const refused = await op(browser(), "token.create", {
    name: "Desktop-App · fake",
    appSession: true,
  });
  expect(refused.status).toBe(422);
  expect(refused.body.error.code).toBe("validation");
  const named = await op(browser(), "token.create", {
    name: "Desktop-App · fake",
  });
  expect(named.body.appSession).toBe(false);
  expect(
    (await op({ bearer: named.body.token }, "connection.pair")).status,
  ).toBe(403);
});

it("ends the app's session at once when it is revoked", async () => {
  const app = await appSession("revokebox");
  expect((await op({ bearer: app.token }, "connection.pair")).status).toBe(200);
  expect((await op(browser(), "token.revoke", { id: app.id })).status).toBe(
    200,
  );
  const refused = await op({ bearer: app.token }, "connection.pair");
  expect(refused.status).toBe(401);
  expect((await op({ bearer: app.token }, "me")).status).toBe(401);
});
