import { callOp, EventBus, type OpContext } from "@zack/core";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { getAuth, sessionIdentity } from "./auth.server";

/**
 * A limited token opens the operations of its preset and no other address.
 * Every server route of the app is called, so one the author adds tomorrow is
 * checked without an edit here.
 */
const state = vi.hoisted(() => ({ runtime: undefined as unknown }));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));
// Headers of the page itself, which only the running server can set.
vi.mock("@tanstack/react-start/server", async (original) => ({
  ...(await original<object>()),
  setResponseHeaders: () => {},
}));

type Method = "GET" | "POST" | "DELETE";
type Handler = (input: {
  request: Request;
  params: Record<string, string>;
  next: () => Response;
}) => Promise<Response>;
const files = import.meta.glob<{
  Route: {
    options: { server?: { handlers?: Partial<Record<Method, Handler>> } };
  };
}>("../routes/**/*.{ts,tsx}");

const origin = "https://zack.example.test";
let database: Awaited<ReturnType<typeof createTestDb>>;
let limited: string;
let ordinary: string;
let ended: string;
let file: string;
let line: string;

beforeAll(async () => {
  vi.stubEnv("BETTER_AUTH_URL", origin);
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret-00");
  vi.stubEnv("ZACK_ALLOWED_EMAILS", "mara@example.test");
  vi.stubEnv("ZACK_DEV_OTP", "424242");
  database = await createTestDb();
  const { db } = database;
  state.runtime = { db, bus: new EventBus() };
  const auth = await getAuth();
  const post = (path: string, body: object) =>
    auth.handler(
      new Request(`${origin}/api/auth${path}`, {
        method: "POST",
        headers: { "content-type": "application/json", origin },
        body: JSON.stringify(body),
      }),
    );
  const email = "mara@example.test";
  await post("/email-otp/send-verification-otp", { email, type: "sign-in" });
  const signedIn = await post("/sign-in/email-otp", { email, otp: "424242" });
  const cookie = signedIn.headers
    .getSetCookie()
    .map((value) => value.split(";")[0])
    .join("; ");
  const actor = (await sessionIdentity(new Headers({ cookie })))?.actor;
  if (!actor) throw new Error("no session");
  await enableTestAreas(db);
  const ctx: OpContext = { db, actor, via: "ui", now: new Date() };
  const create = async (input: object) =>
    (await callOp(ctx, "token.create", { name: "Phone bot", ...input })).token;
  limited = await create({ only: "inbox" });
  ordinary = await create({});
  ended = (
    await callOp(
      { ...ctx, now: new Date(Date.now() - 40 * 86_400_000) },
      "token.create",
      { name: "Old bot", only: "inbox", days: 30 },
    )
  ).token;
  line = (await callOp(ctx, "line.credential", {})).secret;
  const form = new FormData();
  form.set("file", new File(["figures"], "figures.txt"));
  const { upload } = await import("./http.server");
  const stored = await upload(
    new Request(`${origin}/api/v1/files`, {
      method: "POST",
      headers: { authorization: `Bearer ${ordinary}` },
      body: form,
    }),
  );
  file = (await stored.json()).data.id;
}, 120_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await database?.close();
});

/** What fills the open part of an address: every one that means something. */
const fillings: Record<string, string[]> = {
  "/api/v1/crm/$": [
    "contacts",
    "contact",
    "contact-update",
    "contact-archive",
    "interaction",
  ],
  "/api/v1/relay/$": [
    "send",
    "channels",
    "messages",
    "messages?channel=general",
    "unread",
    "read",
    "stream",
  ],
  "/api/v1/line/$": [
    "bot",
    "link",
    "unlink",
    "send",
    "delivered",
    "agents",
    "settings",
    "today",
    "cards",
    "press",
    "stream",
    "agent/stream?instance=limited-token",
    "agent/taken",
    "agent/answer",
  ],
  "/api/auth/$": [
    "get-session",
    "token",
    "device/approve",
    "oauth2/authorize",
    "oauth2/token",
    "oauth2/userinfo",
    "list-sessions",
  ],
};
const visited: string[] = [];
async function* addresses() {
  for (const [path, load] of Object.entries(files)) {
    if (path.includes(".test.")) continue;
    visited.push(path);
    const { Route } = await load();
    const handlers = Route.options.server?.handlers;
    if (!handlers) continue;
    // "../routes/api/v1/files/$id.ts" (or .tsx), with [.] for a dot that is one.
    const route = path
      .slice("../routes".length)
      .replace(/\.tsx?$/, "")
      .replaceAll("[.]", "\0")
      .replaceAll(".", "/")
      .replaceAll("\0", ".");
    if (route === "/api/v1/op/$name") continue;
    for (const [method, handler] of Object.entries(handlers) as [
      Method,
      Handler,
    ][])
      for (const value of fillings[route] ?? [file]) {
        const name = /\$(\w*)$/.exec(route)?.[1];
        const [filled, search] = value.split("?");
        yield {
          route,
          method,
          address:
            name === undefined ? route : route.replace(/\$\w*$/, () => value),
          call: (token?: string) =>
            handler({
              request: new Request(
                `${origin}${route.replace(/\$\w*$/, () => filled)}${search ? `?${search}` : ""}`,
                {
                  method,
                  headers: {
                    host: new URL(origin).host,
                    accept: "application/json, text/event-stream",
                    "content-type": "application/json",
                    ...(token ? { authorization: `Bearer ${token}` } : {}),
                  },
                  body:
                    method === "POST"
                      ? JSON.stringify(
                          route === "/api/v1/code"
                            ? { code: "return 1" }
                            : { jsonrpc: "2.0", id: 1, method: "tools/list" },
                        )
                      : undefined,
                },
              ),
              params: { [name || "_splat"]: filled },
              // A route that is also a page goes on to draw it.
              next: () => new Response("the page"),
            }),
        };
        if (name === undefined) break;
      }
  }
}
/** Status and text; a stream is only opened. */
async function answer(response: Response) {
  const { status } = response;
  if (response.headers.get("content-type")?.startsWith("text/event-stream")) {
    await response.body?.cancel();
    return { status, text: "a stream" };
  }
  return { status, text: await response.text() };
}

it("opens no route but the operations", async () => {
  const refused = new Set<string>();
  const wrong: string[] = [];
  for await (const { route, method, address, call } of addresses()) {
    const got = await answer(await call(limited));
    const past = await answer(await call(ended));
    const anonymous = await answer(await call());
    const at = `${method} ${address}`;
    if (got.status === 403 && got.text.includes("only covers the inbox")) {
      refused.add(`${method} ${route}`);
      if (past.status !== 401) wrong.push(`${at}: ended, ${past.status}`);
      // It is the limit that closes it, not a request nobody could make.
      const open = await answer(await call(ordinary));
      if (open.status === 401 || open.text.includes("only covers the inbox"))
        wrong.push(`${at}: ordinary, ${open.status}`);
    } else if (
      // Not a sign-in there, or a public page: the token makes no difference.
      got.status !== anonymous.status ||
      (got.status !== 401 && got.text !== anonymous.text)
    )
      wrong.push(`${at}: ${got.status}, without ${anonymous.status}`);
  }
  expect(wrong).toEqual([]);
  // Pages with a server handler count as well.
  expect(visited).toContain("../routes/willkommen.tsx");
  expect([...refused].sort()).toEqual([
    "DELETE /mcp",
    "DELETE /mcp/code",
    "DELETE /mcp/readonly",
    "GET /api/v1/crm/$",
    "GET /api/v1/files/$id",
    "GET /api/v1/line/$",
    "GET /api/v1/ops",
    "GET /api/v1/pulse",
    "GET /api/v1/relay/$",
    "GET /api/v1/stream",
    "GET /mcp",
    "GET /mcp/code",
    "GET /mcp/readonly",
    "POST /api/v1/code",
    "POST /api/v1/crm/$",
    "POST /api/v1/files",
    "POST /api/v1/line/$",
    "POST /api/v1/relay/$",
    "POST /mcp",
    "POST /mcp/code",
    "POST /mcp/readonly",
  ]);
}, 60_000);

it("gives the credential of the Telegram line its own routes only", async () => {
  const wrong: string[] = [];
  let own = 0;
  for await (const { route, method, address, call } of addresses()) {
    const got = await answer(await call(line));
    const anonymous = await answer(await call());
    if (route === "/api/v1/line/$" && !address.includes("/agent/")) {
      // Past the credential: a stream, or a body that is wrong.
      if (got.status !== 401) own++;
      continue;
    }
    if (
      got.status !== anonymous.status ||
      (got.status !== 401 && got.text !== anonymous.text)
    )
      wrong.push(
        `${method} ${address}: ${got.status}, without ${anonymous.status}`,
      );
  }
  expect(wrong).toEqual([]);
  expect(own).toBeGreaterThan(10);
  const { postOp } = await import("./http.server");
  for (const name of ["me", "inbox.list", "task.list", "line.show"]) {
    const response = await postOp(
      new Request(`${origin}/api/v1/op/${name}`, {
        method: "POST",
        headers: {
          authorization: `Bearer ${line}`,
          "content-type": "application/json",
        },
        body: "{}",
      }),
      name,
    );
    expect(response.status, name).toBe(401);
  }
  expect(
    await sessionIdentity(
      new Headers({
        authorization: `Bearer ${line}`,
        cookie: `better-auth.session_token=${line}`,
      }),
    ),
  ).toBeNull();
}, 60_000);

it("is no sign-in to the web app", async () => {
  const headers = new Headers({
    authorization: `Bearer ${limited}`,
    cookie: `better-auth.session_token=${limited}`,
  });
  expect(await sessionIdentity(headers)).toBeNull();
});

it("answers the operations of its preset over HTTP", async () => {
  const { postOp } = await import("./http.server");
  const op = async (token: string, name: string, via?: string) => {
    const response = await postOp(
      new Request(`${origin}/api/v1/op/${name}`, {
        method: "POST",
        headers: {
          authorization: `Bearer ${token}`,
          "content-type": "application/json",
          ...(via ? { "x-zack-via": via } : {}),
        },
        body: "{}",
      }),
      name,
    );
    return { status: response.status, body: await response.json() };
  };
  expect(await op(limited, "me")).toMatchObject({
    status: 200,
    body: { data: { handle: "mara", token: { only: "inbox" } } },
  });
  expect((await op(limited, "me")).body.data).not.toHaveProperty("role");
  expect((await op(limited, "inbox.list")).status).toBe(200);
  // Without "open" it would read the past as well.
  expect((await op(limited, "request.list")).status).toBe(403);
  for (const via of [undefined, "cli", "mcp"])
    for (const name of ["prime", "task.list", "search", "task.create"])
      expect(await op(limited, name, via), `${name} ${via}`).toMatchObject({
        status: 403,
        body: {
          error: {
            message: `This token only covers the inbox of its person, not ${name}.`,
          },
        },
      });
  expect((await op(ended, "me")).status).toBe(401);
});
