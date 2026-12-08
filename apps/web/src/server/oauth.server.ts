import { getLocalJwksSource } from "@better-auth/oauth-provider/internal";
import { type Db, schema as s } from "@zack/core";
import {
  createDpopReplayStore,
  requestToResourceInput,
  verifyAccessTokenRequest,
} from "better-auth/oauth2";
import { and, eq, gt, isNull, or, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { connectionClaim, getAuth, mcpResource } from "./auth.server";
import { getRuntime } from "./runtime.server";

/** Classic API tokens; everything else on the bearer is an OAuth access token. */
export const isApiToken = (token: string) => token.startsWith("zk_");

/**
 * Resolves an OAuth access token to the agent behind its connection. The
 * token must be signed by this server, unexpired and bound to `<origin>/mcp`;
 * the connection row decides who the agent is and what it may do, so a
 * revoke or downgrade on the Agents page takes effect on the next request.
 * A token works only for the approval it was minted for (`zcn`), never for a
 * later one of the same client, and only while its refresh family lives.
 */
export async function oauthActor(
  request: Request,
  now = new Date(),
  touch = true,
) {
  const auth = await getAuth();
  const context = await auth.$context;
  const baseURL = context.baseURL;
  const origin = new URL(baseURL).origin;
  let claims: Awaited<ReturnType<typeof verifyAccessTokenRequest>>;
  try {
    claims = await verifyAccessTokenRequest(requestToResourceInput(request), {
      ...getLocalJwksSource(
        context as unknown as Parameters<typeof getLocalJwksSource>[0],
        request,
      ),
      verifyOptions: {
        issuer: baseURL,
        audience: mcpResource(origin),
        requiredClaims: ["azp"],
      },
      dpop: { replayStore: createDpopReplayStore(context) },
    });
  } catch {
    return null;
  }
  const userId = typeof claims.sub === "string" ? claims.sub : null;
  const clientId = typeof claims.azp === "string" ? claims.azp : null;
  const connectionId = claims[connectionClaim];
  if (!userId || !clientId || typeof connectionId !== "string") return null;
  const { db } = await getRuntime();
  const owner = alias(s.actor, "owner");
  const [row] = await db
    .select({ connection: s.agentConnection, agent: s.actor, owner })
    .from(s.agentConnection)
    .innerJoin(s.actor, eq(s.actor.id, s.agentConnection.agentId))
    .innerJoin(owner, eq(owner.id, s.agentConnection.ownerId))
    .where(
      and(
        eq(s.agentConnection.id, connectionId),
        eq(s.agentConnection.clientId, clientId),
        eq(owner.userId, userId),
        isNull(owner.disabledAt),
        isNull(s.agentConnection.revokedAt),
        or(
          isNull(s.agentConnection.expiresAt),
          gt(s.agentConnection.expiresAt, now.toISOString()),
        ),
      ),
    );
  if (!row) return null;
  // A replayed refresh token ends its family (Better Auth deletes the rows);
  // access tokens of that family end with it, not 15 minutes later.
  const scope = typeof claims.scope === "string" ? claims.scope : "";
  if (scope.split(" ").includes("offline_access")) {
    const [family] = await db
      .select({ id: s.oauthRefreshToken.id })
      .from(s.oauthRefreshToken)
      .where(
        and(
          eq(s.oauthRefreshToken.clientId, clientId),
          eq(s.oauthRefreshToken.userId, userId),
          isNull(s.oauthRefreshToken.revoked),
          gt(s.oauthRefreshToken.expiresAt, now),
        ),
      )
      .limit(1);
    if (!family) return null;
  }
  const last = row.connection.lastUsedAt
    ? Date.parse(row.connection.lastUsedAt)
    : 0;
  if (touch && now.getTime() - last > 60_000)
    await db
      .update(s.agentConnection)
      .set({ lastUsedAt: now.toISOString() })
      .where(eq(s.agentConnection.id, row.connection.id));
  return {
    actor: row.agent,
    scopes: row.connection.scopes,
    connectionId: row.connection.id,
  };
}

/**
 * The agent behind a still-live connection, read inside the write
 * transaction (the row is share-locked), so a disconnect that commits first
 * stops the write.
 */
export async function connectedAgent(db: Db, connectionId: string) {
  const owner = alias(s.actor, "owner");
  const [row] = await db
    .select({ agent: s.actor })
    .from(s.agentConnection)
    .innerJoin(s.actor, eq(s.actor.id, s.agentConnection.agentId))
    .innerJoin(owner, eq(owner.id, s.agentConnection.ownerId))
    .where(
      and(
        eq(s.agentConnection.id, connectionId),
        isNull(owner.disabledAt),
        isNull(s.agentConnection.revokedAt),
        or(
          isNull(s.agentConnection.expiresAt),
          gt(s.agentConnection.expiresAt, sql`clock_timestamp()`),
        ),
      ),
    )
    .for("share", { of: s.agentConnection });
  return row?.agent ?? null;
}

/** RFC 9728 challenge: where to find the authorization server, what to ask for. */
export function bearerChallenge(origin: string) {
  return `Bearer resource_metadata="${origin}/.well-known/oauth-protected-resource/mcp", scope="zack:work"`;
}
