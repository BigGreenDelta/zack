import { randomUUID } from "node:crypto";
import { and, desc, eq, gt, inArray, isNotNull, isNull } from "drizzle-orm";
import { z } from "zod";
import {
  actor,
  agentConnection,
  keyBundle,
  keyLease,
  type PriorKeyRelease,
  worker,
} from "../db/schema.ts";
import { conflict, forbidden } from "../errors.ts";
import { defineOp, type OpContext, type RunContext } from "./define.ts";
import { recordId, slug } from "./fields.ts";
import { collectionOf, standing } from "./key-bundles.ts";
import {
  assertRequestTaskAvailable,
  assertRequestTaskVisible,
} from "./request-access.ts";
import { effectiveActionMode } from "./request-policy.ts";
import { requestLine } from "./request-text.ts";

type Lease = typeof keyLease.$inferSelect;
type Actor = typeof actor.$inferSelect;

/** A ready, manual agent lease without a second reviewer was approved by its person. */
export function canExtend(lease: Lease) {
  return (
    lease.stage === "ready" &&
    !lease.automatic &&
    !lease.originId &&
    lease.scope.needsOwner === false &&
    !lease.context.runId &&
    lease.personId !== lease.requesterId
  );
}

export async function releasesOf(
  ctx: OpContext,
  personId: string,
  bundleId?: string,
) {
  return (
    await ctx.db
      .select({ lease: keyLease, handle: actor.handle })
      .from(keyLease)
      .innerJoin(actor, eq(actor.id, keyLease.requesterId))
      .innerJoin(keyBundle, eq(keyBundle.id, keyLease.bundleId))
      .where(
        and(
          eq(keyLease.personId, personId),
          eq(actor.ownerId, personId),
          eq(actor.kind, "agent"),
          isNull(actor.disabledAt),
          eq(keyLease.stage, "ready"),
          eq(keyLease.automatic, false),
          isNull(keyLease.originId),
          isNull(keyLease.revokedAt),
          isNull(keyBundle.archivedAt),
          eq(keyLease.revision, keyBundle.revision),
          gt(keyLease.expiresAt, ctx.now.toISOString()),
          bundleId ? eq(keyLease.bundleId, bundleId) : undefined,
        ),
      )
      .orderBy(desc(keyLease.expiresAt))
  ).filter(({ lease }) => canExtend(lease));
}

export function sameDestination(
  lease: Lease,
  agentId: string,
  machine: string | null,
) {
  return (
    lease.requesterId === agentId &&
    (!lease.machine || lease.machine === machine)
  );
}

export function sameNames(a: string[], b: string[]) {
  return a.length === b.length && a.every((name) => b.includes(name));
}

export async function priorRelease(
  ctx: OpContext,
  personId: string,
  intent: Pick<
    Lease,
    "bundleId" | "requesterId" | "machine" | "requested" | "minutes" | "context"
  >,
): Promise<PriorKeyRelease | undefined> {
  const prior = (await releasesOf(ctx, personId, intent.bundleId))
    .filter(
      ({ lease }) =>
        !sameDestination(lease, intent.requesterId, intent.machine),
    )
    .map(({ lease, handle }) => {
      const differences: PriorKeyRelease["differences"] = [];
      const until = lease.expiresAt ?? "";
      if (!sameNames(lease.selected, intent.requested))
        differences.push("names");
      if (Date.parse(until) - +ctx.now < intent.minutes * 60_000)
        differences.push("time");
      if (
        intent.context.runId ||
        lease.context.taskId !== intent.context.taskId
      )
        differences.push("scope");
      if (lease.machine && !intent.machine) differences.push("machine");
      return {
        id: lease.id,
        handle,
        machine: lease.machine,
        until,
        names: lease.selected,
        differences,
      };
    });
  return prior.find((p) => !p.differences.length) ?? prior[0];
}

/** Hosts explicitly reported by an agent's own connections, workers or requests. */
export async function extensionTargets(ctx: OpContext) {
  if (ctx.actor.kind !== "human") return [];
  const agents = await ctx.db
    .select({ id: actor.id, handle: actor.handle })
    .from(actor)
    .where(
      and(
        eq(actor.kind, "agent"),
        eq(actor.ownerId, ctx.actor.id),
        isNull(actor.disabledAt),
      ),
    )
    .orderBy(actor.handle);
  const ids = agents.map((a) => a.id);
  if (!ids.length) return [];
  const [connections, workers, requests] = await Promise.all([
    ctx.db
      .select({
        agentId: agentConnection.agentId,
        capabilities: agentConnection.capabilities,
      })
      .from(agentConnection)
      .where(
        and(
          eq(agentConnection.ownerId, ctx.actor.id),
          isNotNull(agentConnection.issuedAt),
          isNull(agentConnection.revokedAt),
        ),
      ),
    ctx.db
      .select({ agentId: worker.agentId, machine: worker.machine })
      .from(worker)
      .where(inArray(worker.agentId, ids)),
    ctx.db
      .selectDistinct({
        agentId: keyLease.requesterId,
        machine: keyLease.machine,
      })
      .from(keyLease)
      .where(
        and(
          inArray(keyLease.requesterId, ids),
          eq(keyLease.personId, ctx.actor.id),
        ),
      ),
  ]);
  return agents.map(({ id, handle }) => ({
    handle,
    machines: [
      ...new Set([
        ...[...workers, ...requests]
          .filter((r) => r.agentId === id)
          .map((r) => r.machine),
        ...connections
          .filter((c) => c.agentId === id)
          .flatMap((c) =>
            c.capabilities.flatMap((capability) => {
              const machine = /^Shell auf (\S{1,120})$/.exec(capability)?.[1];
              return machine ? [machine] : [];
            }),
          ),
      ]),
    ]
      .filter((machine): machine is string => !!machine)
      .sort(),
  }));
}

export async function extensionSource(
  ctx: RunContext,
  id: string,
  recipient: Actor,
  machine: string | null,
) {
  if (
    ctx.actor.kind !== "human" ||
    recipient.kind !== "agent" ||
    recipient.disabledAt ||
    recipient.ownerId !== ctx.actor.id
  )
    forbidden(
      "Only the reviewer may extend this release to their own active agent.",
    );
  const source = (await releasesOf(ctx, ctx.actor.id)).find(
    ({ lease }) => lease.id === id,
  );
  if (!source)
    conflict(
      "The original release is unavailable or ended. Request fresh approval.",
    );
  const { lease } = source;
  if (
    sameDestination(lease, recipient.id, machine) ||
    (lease.machine && !machine)
  )
    forbidden(
      "Choose a different agent or machine and keep a machine-bound release bound.",
    );
  const bundle = await ctx.db.query.keyBundle.findFirst({
    where: eq(keyBundle.id, lease.bundleId),
  });
  const owner =
    bundle &&
    (await ctx.db.query.actor.findFirst({
      where: eq(actor.id, bundle.ownerId),
    }));
  if (
    !bundle ||
    !owner ||
    owner.disabledAt ||
    (!lease.ownerApproved &&
      (bundle.alwaysAsk || !(await standing(ctx, bundle, ctx.actor)))) ||
    (await effectiveActionMode({ ...ctx, actor: recipient }, "other")) ===
      "never"
  )
    forbidden("Request fresh approval for these keys.");
  const asAgent = { ...ctx, actor: recipient };
  await assertRequestTaskVisible(asAgent, lease.context.taskId);
  await assertRequestTaskAvailable(asAgent, lease.context.taskId);
  return { lease, bundle };
}

export function extensionTerms(source: Lease) {
  return {
    originId: source.id,
    stage: "ready" as const,
    expiresAt: source.expiresAt,
    minutes: source.minutes,
    selected: source.selected,
    vouched: true,
    ownerApproved: source.ownerApproved,
    automatic: false,
  };
}

export async function recordExtension(
  ctx: RunContext,
  lease: Lease,
  onlyLease = false,
) {
  await ctx.audit.flush(
    "Extended a key release.",
    undefined,
    { entity: "key_lease", id: lease.id },
    onlyLease,
  );
}

export const extend = defineOp({
  name: "key.extend",
  mcp: "code-only",
  kind: "write",
  summary: "As reviewer, extend a release to your agent on a known machine.",
  positional: ["id", "agent", "machine"],
  input: z.strictObject({
    id: recordId,
    agent: slug,
    machine: requestLine(120),
  }),
  async handler(ctx, { id, agent, machine }) {
    if (ctx.actor.kind !== "human")
      forbidden("Only the reviewer may extend a release.");
    const recipient = await ctx.db.query.actor.findFirst({
      where: eq(actor.handle, agent),
    });
    if (!recipient || recipient.ownerId !== ctx.actor.id)
      forbidden("Choose one of your own active agents.");
    const { lease, bundle } = await extensionSource(
      ctx,
      id,
      recipient,
      machine,
    );
    if (
      !(await extensionTargets(ctx)).some(
        (t) => t.handle === agent && t.machines.includes(machine),
      )
    )
      forbidden(
        "That machine is unknown for this agent. Ask it to request the keys from there.",
      );
    const existing = await ctx.db.query.keyLease.findFirst({
      where: and(
        eq(keyLease.originId, id),
        eq(keyLease.requesterId, recipient.id),
        eq(keyLease.machine, machine),
      ),
      orderBy: desc(keyLease.createdAt),
    });
    if (existing?.revokedAt)
      conflict("This extension ended. Ask the agent to request it again.");
    const row =
      existing ??
      (await ctx.audit.insert("key_lease", {
        ...extensionTerms(lease),
        id: randomUUID(),
        batchId: randomUUID(),
        machine,
        bundleId: bundle.id,
        requesterId: recipient.id,
        personId: ctx.actor.id,
        requested: lease.selected,
        context: lease.context,
        scope: lease.scope,
        revision: lease.revision,
      }));
    if (!existing) await recordExtension(ctx, row);
    return {
      id: row.id,
      originId: id,
      agent,
      machine,
      collection: collectionOf(bundle),
      names: row.selected,
      expiresAt: row.expiresAt,
    };
  },
});
