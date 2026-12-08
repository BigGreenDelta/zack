import { and, desc, eq, gt, isNotNull, isNull, or, sql } from "drizzle-orm";
import { actor, agentRun, keyBundle, keyLease, request } from "../db/schema.ts";
import { conflict } from "../errors.ts";
import type { RunContext } from "./define.ts";
import { configuredStore } from "./key-bundles.ts";
import {
  requestTaskAvailable,
  requestTaskVisibility,
} from "./request-access.ts";
import { effectiveActionMode } from "./request-policy.ts";

export async function activeDeviceGrant(
  ctx: RunContext,
  match: { bundle: string; device: string } | { id: string },
) {
  const person = ctx.actor.kind === "human" ? ctx.actor.id : ctx.actor.ownerId;
  if (!person) conflict("The recipient needs an active human identity.");
  const now = ctx.now.toISOString();
  const mode = await effectiveActionMode(ctx, "other");
  const [delivery] = await ctx.db
    .select({
      id: keyLease.id,
      expiresAt: keyLease.expiresAt,
      ref: request.secretRef,
      vault: keyBundle.vault,
      variables: keyBundle.variables,
      store: keyLease.store,
    })
    .from(keyLease)
    .innerJoin(request, eq(request.id, keyLease.id))
    .innerJoin(keyBundle, eq(keyBundle.id, keyLease.bundleId))
    .where(
      and(
        "id" in match
          ? eq(keyLease.id, match.id)
          : and(
              eq(keyBundle.name, match.bundle),
              eq(keyLease.device, match.device),
            ),
        eq(request.requesterId, ctx.actor.id),
        eq(keyLease.personId, person),
        eq(keyLease.store, configuredStore()),
        eq(keyLease.revision, keyBundle.revision),
        isNull(keyBundle.archivedAt),
        isNotNull(keyLease.releasedAt),
        gt(keyLease.expiresAt, now),
        isNull(keyLease.revokedAt),
        isNull(request.stoppedAt),
        isNull(request.closedAt),
        requestTaskAvailable(request.taskId),
        requestTaskVisibility(ctx, request.taskId),
        sql`exists(select 1 from ${actor} where ${actor.id}=${keyBundle.ownerId} and ${actor.disabledAt} is null)`,
        or(
          isNull(request.runId),
          sql`exists(select 1 from ${agentRun} where ${agentRun.id}=${request.runId} and ${agentRun.agentId}=${ctx.actor.id} and ${agentRun.workerId} is not distinct from (${keyLease.scope}->>'workerId')::uuid and ${agentRun.state}='running' and ${agentRun.cancelRequestedAt} is null and ${agentRun.leaseUntil}>${now} and ${agentRun.deadline}>${now})`,
        ),
        mode === "approval" ? eq(keyLease.automatic, false) : undefined,
      ),
    )
    .orderBy(desc(keyLease.createdAt))
    .limit(1);
  if (!delivery?.ref || mode === "never")
    conflict("No active release for this device. Request access first.");
  return { ...delivery, ref: `secret://${delivery.ref}` };
}
