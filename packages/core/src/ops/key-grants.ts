import { and, desc, eq, gt, isNull } from "drizzle-orm";
import { actor, agentRun, keyBundle, keyLease } from "../db/schema.ts";
import { conflict, forbidden, validation } from "../errors.ts";
import type { RunContext } from "./define.ts";
import { collectionOf, grantedIn, keyRef, standing } from "./key-bundles.ts";
import { releasesOf, sameDestination } from "./key-extensions.ts";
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
  if (!hits.length) await explainMissing(ctx, inputName, machine, bundleId);
  if (new Set(hits.map((h) => h.bundle.id)).size > 1)
    validation(
      grantedIn(
        inputName,
        hits.map((h) => collectionOf(h.bundle)),
      ),
    );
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

/**
 * Says which of the cases it is, so an agent can tell its person in one
 * sentence. `whole` explains a whole collection by its latest grant.
 */
export async function explainMissing(
  ctx: RunContext,
  inputName: string,
  machine?: string,
  bundleId?: string,
  whole = false,
): Promise<never> {
  const rows = await ctx.db
    .select({ lease: keyLease, bundle: keyBundle })
    .from(keyLease)
    .innerJoin(keyBundle, eq(keyBundle.id, keyLease.bundleId))
    .where(
      and(
        eq(keyLease.requesterId, ctx.actor.id),
        bundleId ? eq(keyLease.bundleId, bundleId) : undefined,
      ),
    )
    .orderBy(desc(keyLease.createdAt))
    .limit(50);
  const hit = whole
    ? rows[0]
    : rows.find(({ lease, bundle }) =>
        lease.requested.includes(bundle.aliases[inputName] ?? inputName),
      );
  // With its collection when known: two projects may share the name.
  const known =
    hit?.bundle ??
    (bundleId
      ? await ctx.db.query.keyBundle.findFirst({
          where: eq(keyBundle.id, bundleId),
        })
      : undefined);
  const shown = !known
    ? inputName
    : whole
      ? collectionOf(known)
      : keyRef(known, known.aliases[inputName] ?? inputName);
  const ask = `Request it with key.request ${shown}, a reason and minutes.`;
  if (
    ctx.actor.kind === "agent" &&
    ctx.actor.ownerId &&
    bundleId &&
    known &&
    (!hit || !sameDestination(hit.lease, ctx.actor.id, machine ?? null))
  ) {
    const similar = (await releasesOf(ctx, ctx.actor.ownerId, bundleId)).find(
      ({ lease }) =>
        !sameDestination(lease, ctx.actor.id, machine ?? null) &&
        (whole
          ? lease.selected.length > 0
          : lease.selected.includes(known.aliases[inputName] ?? inputName)),
    );
    if (similar) {
      const { lease, handle } = similar;
      const where = lease.machine
        ? `machine ${lease.machine}`
        : "any machine of that agent";
      const names = lease.selected
        .map((name) => keyRef(known, name))
        .join(", ");
      conflict(
        `${shown} was approved for ${where} as @${handle}. Request it again from here for ${names}, with a reason and minutes within the time left (ends ${lease.expiresAt}). Your person can extend the existing release with one click. Pass on the /inbox?r= link returned by key.request.`,
      );
    }
  }
  if (!hit) {
    if (ctx.actor.kind === "human" && known) {
      const owner = await ctx.db.query.actor.findFirst({
        where: eq(actor.id, known.ownerId),
      });
      forbidden(
        `You have no access to ${shown}. Ask @${owner?.handle ?? "the owner"} to grant it, or ${ask[0].toLowerCase()}${ask.slice(1)}`,
      );
    }
    conflict(`No grant for ${shown}. ${ask}`);
  }
  const { lease, bundle } = hit;
  const name = bundle.aliases[inputName] ?? inputName;
  // The same order as key.status: withdrawn, ended, expired, then the rest.
  if (lease.context.withdrawn)
    conflict(`The request for ${shown} was withdrawn. ${ask}`);
  if (lease.revokedAt) conflict(`The grant for ${shown} was ended. ${ask}`);
  if (lease.expiresAt && Date.parse(lease.expiresAt) <= +ctx.now)
    conflict(`The grant for ${shown} expired at ${lease.expiresAt}. ${ask}`);
  const pending = lease.stage === "person" || lease.stage === "owner";
  if (pending && Date.parse(lease.context.deadline) <= +ctx.now)
    conflict(
      `The request for ${shown} expired at ${lease.context.deadline} without an answer. ${ask}`,
    );
  if (pending)
    conflict(
      `${shown} still waits for approval. Check key.status ${lease.batchId}.`,
    );
  if (
    lease.stage === "refused" ||
    (whole ? !lease.selected.length : !lease.selected.includes(name))
  )
    conflict(
      `${shown} was refused${lease.context.note ? ` with this note: ${lease.context.note}` : ""}. Tell your person before you ask again.`,
    );
  if (lease.revision !== bundle.revision)
    conflict(
      `The grant for ${shown} ended because its access or values changed. ${ask}`,
    );
  if (lease.machine && lease.machine !== machine)
    conflict(
      `${shown} was approved for machine ${lease.machine}. Request it again from here and pass on the card link returned by key.request.`,
    );
  conflict(`The grant for ${shown} is no longer valid. ${ask}`);
}
