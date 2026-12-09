import { verifyOAuthQueryParams } from "@better-auth/oauth-provider";
import { type GrantService, OpError, schema as s } from "@zack/core";
import { and, eq, sql } from "drizzle-orm";
import { asSignedIn, deviceHolder, getAuth } from "./auth.server";
import { getRuntime } from "./runtime.server";

function authError(error: unknown): never {
  const body =
    error && typeof error === "object" && "body" in error
      ? (error.body as { error?: string; error_description?: string })
      : undefined;
  const code = body?.error;
  if (code === "expired_token")
    throw new OpError(
      "conflict",
      "Dieser Link ist abgelaufen. Lass den Agent einen neuen schicken.",
    );
  if (code === "invalid_request" || code === "invalid_signature")
    throw new OpError(
      "not_found",
      "Diese Anfrage gibt es nicht (mehr). Lass den Agent einen neuen Link schicken.",
    );
  if (code === "access_denied")
    throw new OpError("forbidden", "Diese Anfrage gehört jemand anderem.");
  throw error;
}

function clientName(
  client: { name: string | null; clientId: string } | undefined,
) {
  return client?.name?.trim().slice(0, 80) || null;
}

/**
 * Better Auth's side of agent connections, bound to the signed-in person of
 * one request: the browser session in `headers`, or, for the desktop app's
 * app session, `appUser`, for whom each approval call holds a server-side
 * session of its own (asSignedIn).
 */
export async function createGrants(
  request: Headers,
  appUser?: string | null,
): Promise<GrantService> {
  const auth = await getAuth();
  const { db } = await getRuntime();
  const signedIn = <T>(use: (headers: Headers) => Promise<T>) =>
    appUser ? asSignedIn(appUser, use) : use(request);
  const client = async (clientId: string) => {
    const [row] = await db
      .select({ name: s.oauthClient.name, clientId: s.oauthClient.clientId })
      .from(s.oauthClient)
      .where(eq(s.oauthClient.clientId, clientId));
    return row;
  };
  const deviceRow = async (userCode: string) => {
    const normalized = userCode.replace(/[^a-zA-Z0-9]/g, "").toUpperCase();
    const [row] = await db
      .select()
      .from(s.deviceCode)
      .where(eq(s.deviceCode.userCode, normalized));
    return row;
  };
  return {
    deviceRequest: (userCode) =>
      signedIn(async (headers) => {
        // A sign-in started for this request holds it for that address;
        // otherwise Better Auth binds it to the first signed-in person here.
        const holder = await deviceHolder(db, userCode);
        const me = await auth.api.getSession({ headers });
        if (holder && holder !== me?.user.email.toLowerCase())
          throw new OpError(
            "forbidden",
            "Diesen Link hat schon jemand anderes geöffnet. Nur diese Person kann ihn bestätigen.",
          );
        await auth.api
          .deviceVerify({ query: { user_code: userCode }, headers })
          .catch(authError);
        const row = await deviceRow(userCode);
        if (!row?.oauthClientId)
          throw new OpError("not_found", "Diese Anfrage gibt es nicht (mehr).");
        if (row.userId !== me?.user.id)
          throw new OpError(
            "forbidden",
            "Diesen Link hat schon jemand anderes geöffnet. Nur diese Person kann ihn bestätigen.",
          );
        const found = await client(row.oauthClientId);
        return {
          clientId: row.oauthClientId,
          clientName: clientName(found),
          verifiedHost: null,
          requestedScopes: (row.scope ?? "").split(/\s+/).filter(Boolean),
          requestedAt: new Date(
            row.expiresAt.getTime() - 10 * 60_000,
          ).toISOString(),
          expiresAt: row.expiresAt.toISOString(),
          ip: row.requestIp,
          userAgent: row.requestAgent,
          status: row.status as "pending" | "approved" | "denied",
        };
      }),
    decideDevice: (userCode, decision) =>
      signedIn(async (headers) => {
        const row = await deviceRow(userCode);
        if (!row)
          throw new OpError("not_found", "Diese Anfrage gibt es nicht (mehr).");
        if (decision.approve) {
          // The person's choice replaces what the agent asked for.
          await db
            .update(s.deviceCode)
            .set({ scope: decision.scope })
            .where(
              and(
                eq(s.deviceCode.id, row.id),
                eq(s.deviceCode.status, "pending"),
              ),
            );
          await auth.api
            .deviceApprove({ body: { userCode: row.userCode }, headers })
            .catch(authError);
          return row.deviceCode;
        }
        await auth.api
          .deviceDeny({ body: { userCode: row.userCode }, headers })
          .catch(authError);
        return null;
      }),
    async authorizationRequest(query) {
      const raw = query.replace(/^\?/, "");
      const auth = await getAuth();
      const { secret } = await auth.$context;
      if (!(await verifyOAuthQueryParams(raw, secret)))
        throw new OpError(
          "not_found",
          "Diese Anfrage ist ungültig oder abgelaufen. Starte die Verbindung im Agent neu.",
        );
      const params = new URLSearchParams(raw);
      const clientId = params.get("client_id") ?? "";
      const found = await client(clientId);
      if (!found) throw new OpError("not_found", "Unbekannter Client.");
      const exp = Number(params.get("exp"));
      const verified = URL.parse(clientId);
      return {
        clientId,
        clientName: clientName(found),
        verifiedHost:
          verified?.protocol === "https:" ? verified.hostname : null,
        requestedScopes: (params.get("scope") ?? "")
          .split(/\s+/)
          .filter(Boolean),
        requestedAt: null,
        expiresAt:
          Number.isFinite(exp) && exp > 0
            ? new Date(exp * 1000).toISOString()
            : null,
        ip: null,
        userAgent: null,
        status: "pending",
      };
    },
    decideAuthorization: (query, decision) =>
      signedIn(async (headers) => {
        const raw = query.replace(/^\?/, "");
        const requested = new Set(
          (new URLSearchParams(raw).get("scope") ?? "").split(/\s+/),
        );
        // Better Auth accepts only a subset of what was asked; the connection
        // row holds the person's real choice either way.
        const subset = decision.approve
          ? decision.scope.split(" ").filter((scope) => requested.has(scope))
          : [];
        const result = await auth.api
          .oauth2Consent({
            body: {
              accept: decision.approve,
              oauth_query: raw,
              ...(subset.some((scope) => scope.startsWith("zack:"))
                ? { scope: subset.join(" ") }
                : {}),
            },
            headers,
          })
          .catch(authError);
        return (result as { url: string }).url;
      }),
    async revoke(clientId, ownerUserId) {
      // Approved but unredeemed codes belong to this approval and die with
      // it; a later redemption must not mint tokens for its successor.
      await db
        .delete(s.deviceCode)
        .where(
          and(
            eq(s.deviceCode.oauthClientId, clientId),
            eq(s.deviceCode.userId, ownerUserId),
            eq(s.deviceCode.status, "approved"),
          ),
        );
      // Authorization codes: other verification values are not JSON.
      const value = s.verification.value;
      await db
        .delete(s.verification)
        .where(
          sql`case when ${value} like '{"type":"authorization_code"%' then ${value}::jsonb->'query'->>'client_id' = ${clientId} and ${value}::jsonb->>'userId' = ${ownerUserId} else false end`,
        );
      await db
        .delete(s.oauthAccessToken)
        .where(
          and(
            eq(s.oauthAccessToken.clientId, clientId),
            eq(s.oauthAccessToken.userId, ownerUserId),
          ),
        );
      await db
        .delete(s.oauthRefreshToken)
        .where(
          and(
            eq(s.oauthRefreshToken.clientId, clientId),
            eq(s.oauthRefreshToken.userId, ownerUserId),
          ),
        );
      await db
        .delete(s.oauthConsent)
        .where(
          and(
            eq(s.oauthConsent.clientId, clientId),
            eq(s.oauthConsent.userId, ownerUserId),
          ),
        );
    },
  };
}
