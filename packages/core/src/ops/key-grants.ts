import { and, desc, eq, gt, isNull } from "drizzle-orm";
import { actor, agentRun, keyBundle, keyLease } from "../db/schema.ts";
import { conflict, forbidden, validation } from "../errors.ts";
import type { RunContext } from "./define.ts";
import { standing } from "./key-bundles.ts";
import {
  assertRequestTaskAvailable,
  assertRequestTaskVisible,
} from "./request-access.ts";
import { effectiveActionMode } from "./request-policy.ts";
export async function activeGrants(ctx: RunContext) {
  const personId =
    ctx.actor.kind === "human" ? ctx.actor.id : ctx.actor.ownerId;
  const person =
    personId &&
    (await ctx.db.query.actor.findFirst({ where: eq(actor.id, personId) }));
  const mode = await effectiveActionMode(ctx, "other");
  if (!person || person.disabledAt || mode === "never")
    forbidden("This identity cannot use a grant.");
  const grants = await ctx.db
    .select({ lease: keyLease, bundle: keyBundle })
    .from(keyLease)
    .innerJoin(keyBundle, eq(keyBundle.id, keyLease.bundleId))
    .innerJoin(actor, eq(actor.id, keyBundle.ownerId))
    .where(
      and(
        eq(keyLease.requesterId, ctx.actor.id),
        eq(keyLease.personId, person.id),
        eq(keyLease.stage, "ready"),
        gt(keyLease.expiresAt, ctx.now.toISOString()),
        isNull(keyLease.revokedAt),
        isNull(keyBundle.archivedAt),
        isNull(actor.disabledAt),
        eq(keyBundle.revision, keyLease.revision),
      ),
    )
    .orderBy(desc(keyLease.createdAt));
  return { grants, mode, person };
}
export async function approvedKey(
  ctx: RunContext,
  active: Awaited<ReturnType<typeof activeGrants>>,
  inputName: string,
  machine?: string,
  bundleId?: string,
) {
  const { grants, mode, person } = active;
  const hits = grants.filter(
    ({ lease, bundle }) =>
      (!lease.machine || lease.machine === machine) &&
      (!bundleId || bundle.id === bundleId) &&
      lease.selected.includes(bundle.aliases[inputName] ?? inputName),
  );
  if (!hits.length)
    conflict(
      "No active grant for a requested name on this machine. Use key.request.",
    );
  if (new Set(hits.map((h) => h.bundle.id)).size > 1)
    validation("Use a unique service alias.");
  const { bundle, lease } = hits[0];
  const name = bundle.aliases[inputName] ?? inputName;
  if (
    (!lease.ownerApproved &&
      (bundle.alwaysAsk || !(await standing(ctx, bundle, person)))) ||
    (lease.automatic &&
      (mode !== "self" ||
        !bundle.lowRisk ||
        (bundle.rules[person.id] ?? 0) < lease.minutes))
  )
    forbidden("Request fresh approval for this key.");
  await assertRequestTaskVisible(ctx, lease.context.taskId);
  await assertRequestTaskAvailable(ctx, lease.context.taskId);
  if (
    lease.context.runId &&
    !(await ctx.db.query.agentRun.findFirst({
      where: and(
        eq(agentRun.id, lease.context.runId),
        eq(agentRun.agentId, ctx.actor.id),
        eq(agentRun.state, "running"),
        lease.scope.workerId
          ? eq(agentRun.workerId, lease.scope.workerId)
          : isNull(agentRun.workerId),
        isNull(agentRun.cancelRequestedAt),
        gt(agentRun.deadline, ctx.now.toISOString()),
        gt(agentRun.leaseUntil, ctx.now.toISOString()),
      ),
    }))
  )
    conflict("The associated run ended.");
  return { bundle, lease, name };
}
