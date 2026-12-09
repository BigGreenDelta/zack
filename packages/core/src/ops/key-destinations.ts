import { and, eq, exists, gt, isNotNull, isNull, or, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { permits } from "../access.ts";
import type { Db } from "../db/index.ts";
import { agentConnection, keyLease, oauthClient } from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import type { OpContext } from "./define.ts";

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
      softwareId: oauthClient.softwareId,
      scopes: agentConnection.scopes,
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

export function canPickUp(connection: { scopes: string[] }) {
  return permits(connection.scopes, { kind: "write" });
}

export async function requestDestination(
  ctx: OpContext,
  ownerId: string,
  machine: string | null,
): Promise<Destination> {
  const reported = { machine, connectionId: null };
  if (!machine || !ctx.connectionId) return reported;
  const cli = ctx.via === "cli";
  if (!cli && ctx.via !== "mcp" && ctx.via !== "api") return reported;
  const connections = await connectionsFor(
    ctx.db,
    ctx.now,
    ownerId,
    cli ? ctx.connectionId : undefined,
  );
  const own = connections.filter((row) => row.agentId === ctx.actor.id);
  if (cli && !own.length)
    forbidden("This installation is no longer connected.");
  const matches = cli
    ? own
    : own.filter(
        (row) =>
          (row.softwareId === "zack-cli" || row.softwareId === "zack-pair") &&
          (row.machine === machine ||
            row.machine?.split(" · ")[0].endsWith(` auf ${machine}`)),
      );
  const target = matches.length === 1 ? matches[0] : undefined;
  return target && canPickUp(target)
    ? { machine: target.machine || target.id, connectionId: target.id }
    : reported;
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
