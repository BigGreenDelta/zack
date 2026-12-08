import { createHash, randomUUID, timingSafeEqual } from "node:crypto";
import { setResponseHeaders } from "@tanstack/react-start/server";
import {
  actorForUser,
  type Db,
  invited,
  loginRemoved,
  provisionActor,
  redeemInvitation,
  schema,
  writeTransaction,
} from "@zack/core";
import { APIError, betterAuth } from "better-auth";
import { drizzleAdapter } from "better-auth/adapters/drizzle";
import { createAuthMiddleware } from "better-auth/api";
import { emailOTP } from "better-auth/plugins/email-otp";
import { magicLink } from "better-auth/plugins/magic-link";
import { tanstackStartCookies } from "better-auth/tanstack-start";
import { and, eq, gt, sql } from "drizzle-orm";
import { MailError, sendSignIn } from "./mail.server";
import { getRuntime } from "./runtime.server";

const allowed = (env: string | undefined) =>
  new Set(
    (env ?? "")
      .toLowerCase()
      .split(/[\s,]+/)
      .filter(Boolean),
  );
/** The server's allow list, or an owner's invitation (invite.create). */
async function checkEmail(db: Db, email: string) {
  const address = email.toLowerCase();
  const domain = address.split("@").at(-1) ?? "";
  if (
    !allowed(process.env.ZACK_ALLOWED_EMAILS).has(address) &&
    !allowed(process.env.ZACK_ALLOWED_DOMAINS).has(domain) &&
    !(await invited(db, address))
  ) {
    throw new APIError("FORBIDDEN", {
      message: "Diese E-Mail-Adresse ist nicht zugelassen.",
    });
  }
}

/** Link sign-in lives five minutes, like the code beside it. */
const linkSeconds = 300;
const secureCookies = () =>
  (process.env.BETTER_AUTH_URL ?? "").startsWith("https:");
/**
 * The browser that asked for a sign-in link keeps a cookie bound to it. Only
 * that browser signs in on opening the link, so a mail scanner that fetches
 * it, or anyone the mail is forwarded to, signs in nobody and uses nothing.
 */
export const linkCookie = () =>
  secureCookies() ? "__Host-zack-link" : "zack-link";
const binding = (token: string) =>
  createHash("sha256").update(`zack-link:${token}`).digest("base64url");
/** Only same-site paths: an open redirect would hand the session elsewhere. */
export const safeNext = (next: string | null | undefined) =>
  next?.startsWith("/") && !next.startsWith("//") && !next.includes("\\")
    ? next
    : "/";
/**
 * Tokens minted on the server for an invitation are handed back here instead
 * of being mailed (see signInAs).
 */
const captures = new Map<string, (token: string) => void>();
function createAuth(
  runtime: Awaited<ReturnType<typeof getRuntime>>,
  readOnly = false,
) {
  const { db, bus } = runtime;
  const checkLogin = async (email: string) => {
    await checkEmail(db, email);
    if (await loginRemoved(db, email))
      throw new APIError("FORBIDDEN", {
        message: "Diese E-Mail-Adresse ist nicht zugelassen.",
      });
  };
  const development = process.env.NODE_ENV !== "production";
  const fixedCode = development ? process.env.ZACK_DEV_OTP : undefined;
  if (fixedCode && !/^\d{6}$/.test(fixedCode))
    throw new Error("ZACK_DEV_OTP must have six digits.");
  const secret = process.env.BETTER_AUTH_SECRET;
  const baseURL =
    process.env.BETTER_AUTH_URL ??
    (development ? "http://localhost:4310" : undefined);
  if (!secret || !baseURL)
    throw new Error("BETTER_AUTH_SECRET and BETTER_AUTH_URL are required.");
  if (!development && !(process.env.RESEND_API_KEY && process.env.RESEND_FROM))
    console.warn(
      "Zack cannot send login codes: set RESEND_API_KEY and RESEND_FROM.",
    );
  const auth = betterAuth({
    appName: "Zack",
    secret,
    baseURL,
    database: drizzleAdapter(db, { provider: "pg", schema }),
    // With deferred refresh enabled, even expired GET sessions are read-only.
    ...(readOnly ? { session: { deferSessionRefresh: true } } : {}),
    rateLimit: { enabled: true },
    logger: { disabled: true },
    hooks: {
      before: createAuthMiddleware(async (ctx) => {
        if (
          ctx.path === "/email-otp/send-verification-otp" &&
          ctx.body?.type !== "sign-in"
        ) {
          throw new APIError("FORBIDDEN", {
            message: "Nur Anmeldecodes sind verfügbar.",
          });
        }
        // The link is used only by linkSignIn, which checks the browser.
        if (ctx.path === "/magic-link/verify" && ctx.request)
          throw new APIError("NOT_FOUND");
        if (
          ctx.path === "/email-otp/send-verification-otp" ||
          ctx.path === "/sign-in/email-otp" ||
          ctx.path === "/sign-in/magic-link"
        ) {
          if (typeof ctx.body?.email === "string")
            await checkLogin(ctx.body.email);
        }
      }),
    },
    databaseHooks: {
      session: {
        create: {
          after: async (session) => {
            const removed = await writeTransaction(db, async (tx) => {
              const person = await tx.query.user.findFirst({
                where: eq(schema.user.id, session.userId),
              });
              if (!person || !(await loginRemoved(tx, person.email)))
                return false;
              await tx
                .delete(schema.session)
                .where(eq(schema.session.id, session.id));
              return true;
            });
            if (removed)
              throw new APIError("FORBIDDEN", {
                message: "Diese E-Mail-Adresse ist nicht zugelassen.",
              });
          },
        },
      },
      user: {
        create: {
          before: async (user) => {
            await checkLogin(user.email);
          },
          after: async (user) => {
            await provisionActor(db, user, bus);
          },
        },
      },
    },
    plugins: [
      emailOTP({
        otpLength: 6,
        expiresIn: 300,
        allowedAttempts: 3,
        storeOTP: "hashed",
        ...(fixedCode ? { generateOTP: () => fixedCode } : {}),
        async sendVerificationOTP({ email, otp, type }) {
          if (type !== "sign-in") return;
          await checkLogin(email);
          if (fixedCode) return;
          // The desktop app asks for the code alone.
          await sendSignIn(db, { to: email, code: otp }).catch(mailFailure);
        },
      }),
      magicLink({
        expiresIn: linkSeconds,
        storeToken: "hashed",
        async sendMagicLink({ email, token, url, metadata }, ctx) {
          const capture =
            typeof metadata?.capture === "string"
              ? captures.get(metadata.capture)
              : undefined;
          if (capture) return capture(token);
          await checkLogin(email);
          // One mail, both ways in: the link for this browser, the code for
          // the desktop app and other devices.
          const code = await auth.api.createVerificationOTP({
            body: { email, type: "sign-in" },
          });
          ctx?.setCookie(linkCookie(), binding(token), {
            httpOnly: true,
            secure: secureCookies(),
            sameSite: "lax",
            path: "/",
            maxAge: linkSeconds,
          });
          const next = safeNext(new URL(url).searchParams.get("callbackURL"));
          const link = new URL("/login/link", baseURL);
          link.searchParams.set("token", token);
          if (next !== "/") link.searchParams.set("next", next);
          if (fixedCode) {
            console.info(`Zack sign-in link for ${email}: ${link}`);
            return;
          }
          await sendSignIn(db, {
            to: email,
            code,
            url: link.toString(),
          }).catch(mailFailure);
        },
      }),
      ...(readOnly ? [] : [tanstackStartCookies()]),
    ],
  });
  return auth;
}
function mailFailure(error: unknown): never {
  throw new APIError("INTERNAL_SERVER_ERROR", {
    message:
      error instanceof MailError
        ? error.message
        : "Die E-Mail konnte nicht gesendet werden.",
  });
}
let auth: ReturnType<typeof createAuth> | undefined;
let readOnlyAuth: ReturnType<typeof createAuth> | undefined;
export async function getAuth(readOnly = false) {
  const runtime = await getRuntime();
  if (readOnly) {
    readOnlyAuth ??= createAuth(runtime, true);
    return readOnlyAuth;
  }
  auth ??= createAuth(runtime);
  return auth;
}
export async function sessionIdentity(
  headers: Headers,
  revalidate = false,
  readOnly = false,
) {
  const runtime = await getRuntime();
  const auth = await getAuth(readOnly);
  const session = await auth.api.getSession({
    headers,
    query:
      revalidate || readOnly
        ? { disableCookieCache: true, disableRefresh: true }
        : undefined,
  });
  if (!session) return null;
  const { db, bus } = runtime;
  if (await loginRemoved(db, session.user.email)) return null;
  const actor = readOnly
    ? await actorForUser(db, session.user.id)
    : await provisionActor(db, session.user, bus);
  if (!actor) return null;
  const { id, token } = session.session;
  return {
    actor,
    async revalidateCredential(tx: Db) {
      const [current] = await tx
        .select({ actor: schema.actor })
        .from(schema.session)
        .innerJoin(schema.actor, eq(schema.actor.userId, schema.session.userId))
        .where(
          and(
            eq(schema.session.id, id),
            eq(schema.session.token, token),
            gt(schema.session.expiresAt, sql`clock_timestamp()`),
          ),
        )
        .for("share", { of: schema.session });
      return current?.actor ?? null;
    },
  };
}

const noReferrer = {
  "referrer-policy": "no-referrer",
  "cache-control": "no-store",
};
/** For pages whose address carries a token: never sent on, never cached. */
export function privatePage() {
  setResponseHeaders(new Headers(noReferrer));
}
function readCookie(request: Request, name: string) {
  for (const part of (request.headers.get("cookie") ?? "").split(";")) {
    const [key, ...value] = part.trim().split("=");
    if (key === name) return value.join("=");
  }
}
const sameValue = (a: string, b: string) =>
  a.length === b.length && timingSafeEqual(Buffer.from(a), Buffer.from(b));

/**
 * GET /login/link: signs in when this is the browser that asked for the link
 * and returns the redirect with the session. Anywhere else (a mail scanner,
 * a phone, a forwarded mail) it returns null and the token stays unused.
 */
export async function linkSignIn(request: Request) {
  const url = new URL(request.url);
  const token = url.searchParams.get("token") ?? "";
  const bound = readCookie(request, linkCookie());
  if (!token || !bound || !sameValue(bound, binding(token))) return null;
  const next = safeNext(url.searchParams.get("next"));
  const response = await (await getAuth()).api.magicLinkVerify({
    query: {
      token,
      callbackURL: next,
      errorCallbackURL: `/login?link=abgelaufen${next === "/" ? "" : `&next=${encodeURIComponent(next)}`}`,
    },
    headers: request.headers,
    asResponse: true,
  });
  const headers = new Headers(response.headers);
  headers.append(
    "set-cookie",
    `${linkCookie()}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax${secureCookies() ? "; Secure" : ""}`,
  );
  for (const [key, value] of Object.entries(noReferrer))
    headers.set(key, value);
  return new Response(null, { status: response.status, headers });
}

/**
 * Signs in as an allowed address without a mail: mints a link token through
 * the magic-link plugin, captures it and uses it at once.
 */
async function signInAs(
  email: string,
  name: string,
  headers: Headers,
  next: string,
) {
  const auth = await getAuth();
  const id = randomUUID();
  let token = "";
  captures.set(id, (value) => {
    token = value;
  });
  try {
    await auth.api.signInMagicLink({
      body: { email, name, callbackURL: next, metadata: { capture: id } },
      headers,
    });
  } finally {
    captures.delete(id);
  }
  return auth.api.magicLinkVerify({
    query: { token, callbackURL: next, errorCallbackURL: "/login" },
    headers,
    asResponse: true,
  });
}

/**
 * POST /willkommen from the welcome page's button: uses the invitation link
 * once and signs the person in. A scanner's GET of the mailed link only reads
 * the page. Expired links fall back to the normal sign-in for that address.
 */
export async function invitationSignIn(request: Request) {
  const origin = request.headers.get("origin");
  const site = new URL(process.env.BETTER_AUTH_URL ?? request.url).origin;
  if (origin && origin !== site)
    return new Response("Forbidden", { status: 403 });
  const form = await request.formData().catch(() => null);
  const token = String(form?.get("token") ?? "");
  const { db } = await getRuntime();
  const invitation = await redeemInvitation(db, token);
  const redirect = (location: string) =>
    new Response(null, { status: 303, headers: { location, ...noReferrer } });
  if (invitation.status === "expired")
    return redirect(
      `/login?einladung=abgelaufen&email=${encodeURIComponent(invitation.email)}`,
    );
  if (invitation.status === "invalid")
    return redirect("/login?einladung=ungueltig");
  try {
    const response = await signInAs(
      invitation.email,
      invitation.name,
      request.headers,
      "/",
    );
    const headers = new Headers(response.headers);
    for (const [key, value] of Object.entries(noReferrer))
      headers.set(key, value);
    return new Response(null, { status: 303, headers });
  } catch {
    return redirect("/login?einladung=ungueltig");
  }
}
