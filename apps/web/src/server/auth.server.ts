import {
  actorForUser,
  type Db,
  loginRemoved,
  provisionActor,
  schema,
  writeTransaction,
} from "@zack/core";
import { APIError, betterAuth } from "better-auth";
import { drizzleAdapter } from "better-auth/adapters/drizzle";
import { createAuthMiddleware } from "better-auth/api";
import { emailOTP } from "better-auth/plugins/email-otp";
import { tanstackStartCookies } from "better-auth/tanstack-start";
import { and, eq, gt, sql } from "drizzle-orm";
import { getRuntime } from "./runtime.server";

const allowed = (env: string | undefined) =>
  new Set(
    (env ?? "")
      .toLowerCase()
      .split(/[\s,]+/)
      .filter(Boolean),
  );
function checkEmail(email: string) {
  const address = email.toLowerCase();
  const domain = address.split("@").at(-1) ?? "";
  if (
    !allowed(process.env.ZACK_ALLOWED_EMAILS).has(address) &&
    !allowed(process.env.ZACK_ALLOWED_DOMAINS).has(domain)
  ) {
    throw new APIError("FORBIDDEN", {
      message: "Diese E-Mail-Adresse ist nicht zugelassen.",
    });
  }
}
function createAuth(
  runtime: Awaited<ReturnType<typeof getRuntime>>,
  readOnly = false,
) {
  const { db, bus } = runtime;
  const checkLogin = async (email: string) => {
    checkEmail(email);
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
  return betterAuth({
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
        if (
          ctx.path === "/email-otp/send-verification-otp" ||
          ctx.path === "/sign-in/email-otp"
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
          const key = process.env.RESEND_API_KEY;
          const from = process.env.RESEND_FROM;
          if (!key && development) {
            console.info(`Zack login code for ${email}: ${otp}`);
            return;
          }
          if (!key || !from)
            throw new APIError("INTERNAL_SERVER_ERROR", {
              message: "E-Mail-Versand ist nicht eingerichtet.",
            });
          const response = await fetch("https://api.resend.com/emails", {
            method: "POST",
            headers: {
              authorization: `Bearer ${key}`,
              "content-type": "application/json",
            },
            body: JSON.stringify({
              from,
              to: [email],
              subject: "Zack-Anmeldecode",
              text: `Dein Zack-Anmeldecode lautet ${otp}. Er läuft in fünf Minuten ab.`,
            }),
          }).catch(() => null);
          if (!response?.ok)
            throw new APIError("INTERNAL_SERVER_ERROR", {
              message: "Anmeldecode konnte nicht gesendet werden.",
            });
        },
      }),
      ...(readOnly ? [] : [tanstackStartCookies()]),
    ],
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
