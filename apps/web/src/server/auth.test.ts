import { callOp, EventBus, type InvitationMail, schema as s } from "@zack/core";
import { createTestDb } from "@zack/core/testing";
import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, beforeEach, expect, it, vi } from "vitest";

/** Mails the server would have sent, newest last. */
const mails: { to: string; code: string; url?: string }[] = [];
const runtime = vi.hoisted(() => ({}) as { db?: unknown; bus?: unknown });

vi.mock("./runtime.server", () => ({ getRuntime: async () => runtime }));
vi.mock("./mail.server", () => ({
  MailError: class extends Error {},
  sendSignIn: async (_db: unknown, mail: (typeof mails)[number]) => {
    mails.push(mail);
  },
}));
// Outside a TanStack Start request there is no response to put cookies on.
vi.mock("better-auth/tanstack-start", () => ({
  tanstackStartCookies: () => ({ id: "tanstack-start-cookies" }),
}));
vi.mock("@tanstack/react-start/server", () => ({
  setResponseHeaders: () => undefined,
}));

const origin = "http://localhost:4310";
let database: Awaited<ReturnType<typeof createTestDb>>;
let auth: typeof import("./auth.server");
let ip = 0;

beforeAll(async () => {
  vi.stubEnv("BETTER_AUTH_URL", origin);
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret");
  vi.stubEnv("ZACK_ALLOWED_EMAILS", "allowed@example.test");
  vi.stubEnv("ZACK_ALLOWED_DOMAINS", "");
  vi.stubEnv("ZACK_DEV_OTP", "");
  database = await createTestDb();
  runtime.db = database.db;
  runtime.bus = new EventBus();
  auth = await import("./auth.server");
}, 30_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await database.close();
});
beforeEach(() => {
  mails.length = 0;
  vi.useRealTimers();
});

/** Sends a request through Better Auth's handler, as /api/auth/* does. */
async function api(path: string, body?: unknown, cookie = "") {
  return (await auth.getAuth()).handler(
    new Request(`${origin}/api/auth${path}`, {
      method: body ? "POST" : "GET",
      headers: {
        "content-type": "application/json",
        origin,
        "x-forwarded-for": `10.0.0.${++ip % 250}`,
        ...(cookie ? { cookie } : {}),
      },
      body: body ? JSON.stringify(body) : undefined,
    }),
  );
}
const cookies = (response: Response) =>
  response.headers
    .getSetCookie()
    .map((line) => line.split(";")[0])
    .filter((pair) => !pair.endsWith("="))
    .join("; ");
const session = (response: Response) =>
  response.headers
    .getSetCookie()
    .some((line) => /session_token=[^;]+/.test(line));

/** Asks for a sign-in mail in a browser; returns the browser's cookies and the mail. */
async function askForLink(
  email = "allowed@example.test",
  callbackURL = "/team",
) {
  const response = await api("/sign-in/magic-link", { email, callbackURL });
  expect(response.status).toBe(200);
  const mail = mails.at(-1);
  if (!mail?.url) throw new Error("No link was mailed.");
  return { browser: cookies(response), mail, url: mail.url };
}
const open = (url: string, cookie = "") =>
  auth.linkSignIn(new Request(url, { headers: cookie ? { cookie } : {} }));

it("mails one link and the code, and the link signs in once, in the asking browser", async () => {
  const { browser, mail, url } = await askForLink();
  expect(mail).toMatchObject({ to: "allowed@example.test" });
  expect(mail.code).toMatch(/^\d{6}$/);
  expect(url).toMatch(
    /^http:\/\/localhost:4310\/login\/link\?token=[^&]+&next=%2Fteam$/,
  );
  expect(browser).toMatch(/zack-link=/);

  const signedIn = await open(url, browser);
  expect(signedIn?.status).toBe(302);
  expect(signedIn?.headers.get("location")).toBe(`${origin}/team`);
  expect(signedIn?.headers.get("referrer-policy")).toBe("no-referrer");
  expect(signedIn && session(signedIn)).toBe(true);

  const again = await open(url, browser);
  expect(again?.headers.get("location")).toMatch(/\/login\?link=abgelaufen/);
  expect(again && session(again)).toBe(false);
});

it("lets a mail scanner fetch the link without using it or signing anyone in", async () => {
  const { browser, url } = await askForLink();
  // The scanner has no cookie, or the wrong one.
  expect(await open(url)).toBeNull();
  expect(await open(url, "zack-link=forged")).toBeNull();
  // Better Auth's own verify endpoint is closed to HTTP.
  const token = new URL(url).searchParams.get("token") ?? "";
  const direct = await api(
    `/magic-link/verify?token=${encodeURIComponent(token)}&callbackURL=/`,
  );
  expect(direct.status).toBe(404);
  expect(session(direct)).toBe(false);
  // The person's own click still works afterwards.
  const signedIn = await open(url, browser);
  expect(signedIn && session(signedIn)).toBe(true);
});

it("binds the browser to the newest link only", async () => {
  const first = await askForLink();
  const second = await askForLink();
  expect(await open(first.url, second.browser)).toBeNull();
  const signedIn = await open(second.url, second.browser);
  expect(signedIn && session(signedIn)).toBe(true);
});

it("expires the link after five minutes", async () => {
  const { browser, url } = await askForLink();
  vi.useFakeTimers({ toFake: ["Date"], now: Date.now() + 6 * 60_000 });
  const late = await open(url, browser);
  expect(late?.headers.get("location")).toMatch(/\/login\?link=abgelaufen/);
  expect(late && session(late)).toBe(false);
});

it("keeps only same-site destinations", async () => {
  const response = await api("/sign-in/magic-link", {
    email: "allowed@example.test",
    callbackURL: "https://elsewhere.example/steal",
  });
  expect(response.status).toBe(200);
  expect(mails.at(-1)?.url).not.toContain("elsewhere");
  expect(mails.at(-1)?.url).not.toContain("next=");
  expect(auth.safeNext("//elsewhere.example")).toBe("/");
  expect(auth.safeNext("/\\elsewhere.example")).toBe("/");
  expect(auth.safeNext("/zeit?woche=2")).toBe("/zeit?woche=2");
});

it("still signs in with the code from the same mail", async () => {
  const { mail } = await askForLink();
  const response = await api("/sign-in/email-otp", {
    email: "allowed@example.test",
    otp: mail.code,
  });
  expect(response.status).toBe(200);
  expect(session(response)).toBe(true);
});

it("leaves the desktop app's code sign-in as it was", async () => {
  const sent = await api("/email-otp/send-verification-otp", {
    email: "allowed@example.test",
    type: "sign-in",
  });
  expect(sent.status).toBe(200);
  const mail = mails.at(-1);
  expect(mail?.url).toBeUndefined();
  const response = await api("/sign-in/email-otp", {
    email: "allowed@example.test",
    otp: mail?.code,
  });
  expect(session(response)).toBe(true);
});

it("refuses an address that is neither invited nor allowed", async () => {
  for (const [path, body] of [
    ["/sign-in/magic-link", { email: "stranger@example.test" }],
    [
      "/email-otp/send-verification-otp",
      { email: "stranger@example.test", type: "sign-in" },
    ],
  ] as const) {
    const response = await api(path, body);
    expect(response.status).toBe(403);
  }
  expect(mails).toHaveLength(0);
});

it("lets an invited address in, once through the link and then as usual, until withdrawn", async () => {
  const invitations: InvitationMail[] = [];
  const [owner] = await database.db
    .insert(s.actor)
    .values({ kind: "human", role: "owner", name: "Owner", handle: "owner" })
    .returning();
  const invite = (email: string) =>
    callOp(
      {
        db: database.db,
        actor: owner,
        now: new Date(),
        via: "api",
        mailer: { invitation: async (mail) => void invitations.push(mail) },
      },
      "invite.create",
      { email },
    );
  const welcome = (token: string, from = origin) =>
    auth.invitationSignIn(
      new Request(`${origin}/willkommen`, {
        method: "POST",
        headers: { origin: from },
        body: new URLSearchParams({ token }),
      }),
    );

  await invite("guest@example.test");
  const token = invitations.at(-1)?.token ?? "";
  expect((await welcome(token, "https://elsewhere.example")).status).toBe(403);
  const signedIn = await welcome(token);
  expect(signedIn.status).toBe(303);
  expect(signedIn.headers.get("location")).toBe(`${origin}/`);
  expect(session(signedIn)).toBe(true);
  const user = await database.db.query.user.findFirst({
    where: eq(s.user.email, "guest@example.test"),
  });
  const person = await database.db.query.actor.findFirst({
    where: eq(s.actor.userId, user?.id ?? ""),
  });
  // The invited person is the one who signed in.
  const invitation = await database.db.query.invitation.findFirst({
    where: eq(s.invitation.email, "guest@example.test"),
  });
  expect(person?.id).toBe(invitation?.actorId);
  const used = await welcome(token);
  expect(used.headers.get("location")).toBe("/login?einladung=ungueltig");
  expect(session(used)).toBe(false);
  // The address keeps signing in the normal way.
  expect(
    (await api("/sign-in/magic-link", { email: "guest@example.test" })).status,
  ).toBe(200);

  await invite("late@example.test");
  const late = invitations.at(-1)?.token ?? "";
  await database.db
    .update(s.invitation)
    .set({ expiresAt: sql`now() - interval '1 second'` })
    .where(eq(s.invitation.email, "late@example.test"));
  const expired = await welcome(late);
  expect(expired.headers.get("location")).toBe(
    "/login?einladung=abgelaufen&email=late%40example.test",
  );
  expect(session(expired)).toBe(false);
  expect(
    (await api("/sign-in/magic-link", { email: "late@example.test" })).status,
  ).toBe(200);

  await callOp(
    { db: database.db, actor: owner, now: new Date(), via: "api" },
    "invite.withdraw",
    { email: "late@example.test" },
  );
  expect(
    (await api("/sign-in/magic-link", { email: "late@example.test" })).status,
  ).toBe(403);
});
