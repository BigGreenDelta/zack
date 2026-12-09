import { and, eq, exists, gt, isNotNull, isNull, or, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import type { Db } from "../db/index.ts";
import { agentConnection, keyLease, oauthClient } from "../db/schema.ts";

type Destination = Pick<
  typeof keyLease.$inferSelect,
  "machine" | "connectionId"
>;

export function matchesDestination(
  lease: Destination,
  machine?: string | null,
  connectionId?: string | null,
) {
  return lease.connectionId
    ? lease.connectionId === connectionId
    : !lease.machine || lease.machine === machine;
}

function liveConnection(now: Date) {
  return and(
    isNotNull(agentConnection.issuedAt),
    isNull(agentConnection.revokedAt),
    or(
      isNull(agentConnection.expiresAt),
      gt(agentConnection.expiresAt, now.toISOString()),
    ),
  );
}

export function connectionsFor(
  db: Db,
  now: Date,
  ownerId: string,
  id?: string,
) {
  return db
    .select({
      id: agentConnection.id,
      agentId: agentConnection.agentId,
      machine: oauthClient.name,
    })
    .from(agentConnection)
    .innerJoin(oauthClient, eq(oauthClient.clientId, agentConnection.clientId))
    .where(
      and(
        liveConnection(now),
        eq(agentConnection.ownerId, ownerId),
        id ? eq(agentConnection.id, id) : undefined,
      ),
    );
}

const origin = alias(keyLease, "origin_lease");

export function liveLeaseDestination(db: Db, now: Date) {
  const valid = (
    row:
      | Pick<typeof keyLease, "connectionId" | "requesterId" | "personId">
      | Pick<typeof origin, "connectionId" | "requesterId" | "personId">,
  ) =>
    or(
      isNull(row.connectionId),
      exists(
        db
          .select({ id: agentConnection.id })
          .from(agentConnection)
          .where(
            and(
              eq(agentConnection.id, row.connectionId),
              eq(agentConnection.agentId, row.requesterId),
              eq(agentConnection.ownerId, row.personId),
              liveConnection(now),
            ),
          ),
      ),
    );
  const parent = db
    .select({ id: origin.id })
    .from(origin)
    .where(and(eq(origin.id, keyLease.originId), valid(origin)));
  return sql<boolean>`(${valid(keyLease)} and (${isNull(keyLease.originId)} or ${exists(parent)}))`;
}
