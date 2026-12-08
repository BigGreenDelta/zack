import { cimd } from "@better-auth/cimd";
import { fetchClientMetadataResource } from "@better-auth/cimd/node";
import { mcp } from "@better-auth/mcp";
import { oauthDeviceAuthorization } from "@better-auth/oauth-provider";
import {
  actorForUser,
  type Db,
  loginRemoved,
  provisionActor,
  schema,
  writeTransaction,
} from "@zack/core";
import { accessLevels, levelScope } from "@zack/core/access";
import { APIError, betterAuth } from "better-auth";
import { drizzleAdapter } from "better-auth/adapters/drizzle";
import { createAuthMiddleware } from "better-auth/api";
import { jwt } from "better-auth/plugins";
import { emailOTP } from "better-auth/plugins/email-otp";
import { tanstackStartCookies } from "better-auth/tanstack-start";
import { and, eq, gt, isNull, sql } from "drizzle-orm";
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
/** Zack's scopes, lowest first, plus refresh tokens. */
export const zackScopes = accessLevels.map((level) => levelScope[level]);
const scopes = [...zackScopes, "offline_access"];

/** The one protected resource: tokens are audience-bound to `<origin>/mcp`. */
export const mcpResource = (baseURL: string) =>
  `${baseURL.replace(/\/+$/, "")}/mcp`;

function requestIp(headers: Headers | undefined) {
  const forwarded = headers?.get("x-forwarded-for")?.split(",")[0]?.trim();
  return forwarded || headers?.get("x-real-ip") || null;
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
    rateLimit: {
      enabled: true,
      customRules: {
        // Unauthenticated entry points of agent connections.
        "/device/code": { window: 60, max: 6 },
        "/oauth2/register": { window: 60, max: 10 },
        "/oauth2/token": { window: 60, max: 60 },
        "/device": { window: 60, max: 30 },
      },
    },
    // Session JWTs would share the access-token signing key; agents use OAuth.
    disabledPaths: ["/token"],
    logger: { disabled: true },
    hooks: {
      after: createAuthMiddleware(async (ctx) => {
        // Remember where a device request came from, for the consent page.
        if (ctx.path !== "/device/code") return;
        const returned = ctx.context.returned as { user_code?: unknown } | null;
        if (!returned || typeof returned.user_code !== "string") return;
        await db
          .update(schema.deviceCode)
          .set({
            requestIp: requestIp(ctx.request?.headers ?? ctx.headers),
            requestAgent:
              (ctx.request?.headers ?? ctx.headers)
                ?.get("user-agent")
                ?.slice(0, 200) ?? null,
          })
          .where(eq(schema.deviceCode.userCode, returned.user_code));
      }),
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
      jwt({ disableSettingJwtHeader: true }),
      mcp({
        resource: mcpResource(baseURL),
        loginPage: "/login",
        consentPage: "/verbinden",
        scopes,
        // No client_credentials: every token stands for a person's approval.
        grantTypes: ["authorization_code", "refresh_token"],
        accessTokenExpiresIn: 15 * 60,
        refreshTokenExpiresIn: 30 * 24 * 60 * 60,
        // Rotating refresh tokens; a replayed one is refused, not re-served.
        refreshTokenReuseInterval: 0,
        // Registration alone grants nothing: every client still needs a
        // signed-in person's approval on the consent page. Today's MCP
        // clients and the CLI (one client per installation) register openly.
        allowDynamicClientRegistration: true,
        allowUnauthenticatedClientRegistration: true,
        clientRegistrationDefaultApplicationType: "infer",
        clientRegistrationDefaultScopes: scopes,
        advertisedMetadata: { scopes_supported: scopes },
        extensions: [
          {
            // Every access token names the one approval it was minted for;
            // see oauthActor.
            claims: {
              accessToken: async ({ client, user, scopes, grantType }) => {
                const id =
                  user && (await liveConnection(db, client.clientId, user.id));
                if (!id) return {};
                // Minted from or with a refresh family: lives only as long
                // as that family, whatever scope it was narrowed to.
                const family =
                  grantType === "refresh_token" ||
                  scopes.includes("offline_access");
                return {
                  [connectionClaim]: id,
                  ...(family ? { [familyClaim]: true } : {}),
                };
              },
            },
          },
        ],
      }),
      cimd({ fetchClientMetadataResource, metadataProfile: "mcp-2026-07-28" }),
      oauthDeviceAuthorization({
        expiresIn: "10m",
        interval: "5s",
        userCodeLength: 8,
        verificationUri: "/verbinden",
      }),
      ...(readOnly ? [] : [tanstackStartCookies()]),
    ],
  });
}
/** The access-token claim that binds a token to one agent connection. */
export const connectionClaim = "zcn";
/** Set on access tokens that belong to a refresh family. */
export const familyClaim = "zfam";

/** The approval currently live for this client and person, if any. */
async function liveConnection(
  db: Awaited<ReturnType<typeof getRuntime>>["db"],
  clientId: string,
  userId: string,
) {
  const [row] = await db
    .select({ id: schema.agentConnection.id })
    .from(schema.agentConnection)
    .innerJoin(
      schema.actor,
      eq(schema.actor.id, schema.agentConnection.ownerId),
    )
    .where(
      and(
        eq(schema.agentConnection.clientId, clientId),
        eq(schema.actor.userId, userId),
        isNull(schema.agentConnection.revokedAt),
      ),
    );
  return row?.id;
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
