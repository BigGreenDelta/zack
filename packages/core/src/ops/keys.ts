import { and, desc, eq, gt, isNull, lte, or, sql } from "drizzle-orm";
import { z } from "zod";
import {
  actor,
  agentRun,
  keyBundle,
  keyLease,
  request,
  worker,
} from "../db/schema.ts";
import { conflict, forbidden, found } from "../errors.ts";
import { defineOp, type RunContext } from "./define.ts";
import { getTask, recordId, slug, taskRef } from "./fields.ts";
import { keyApproval } from "./key-approvals.ts";
import {
  bundleByName,
  bundleOps,
  configuredStore,
  minutes,
} from "./key-bundles.ts";
import { activeDeviceGrant } from "./key-pickup.ts";
import { sshOps } from "./key-ssh.ts";
import { effectiveActionMode } from "./request-policy.ts";
import { sealCredential } from "./request-secrets.ts";
import { requestLine, requestText } from "./request-text.ts";
import { consumeRequestApproval, notifyOwner } from "./requests.ts";

type Bundle = typeof keyBundle.$inferSelect;
type Lease = typeof keyLease.$inferSelect;
const device = z
  .string()
  .regex(/^[A-Za-z0-9_-]{43}$/)
  .describe("Public X25519 device key from zack keys device.");
const personOf = (a: typeof actor.$inferSelect) =>
  a.kind === "human" ? a.id : a.ownerId;
function exact(
  bundle: Bundle,
  lease: Pick<
    Lease,
    "device" | "machine" | "minutes" | "personId" | "store" | "scope"
  >,
  requester: typeof actor.$inferSelect,
  reason: string,
  task: string | null,
  run: string | null,
) {
  return {
    bundle: bundle.id,
    revision: bundle.revision,
    vault: bundle.vault,
    variables: bundle.variables.join(", "),
    recipient: requester.handle,
    actor: requester.id,
    person: lease.personId,
    machine: lease.machine,
    worker: lease.scope.workerId ?? "",
    device: lease.device,
    minutes: lease.minutes,
    reason,
    task: task ?? "",
    run: run ?? "",
    store: lease.store,
  };
}
const ask = defineOp({
  name: "key.request",
  kind: "write",
  summary:
    "Ask the bundle owner for scoped access. Supply a reason, minutes and your public device key. Run programs with zack keys run.",
  positional: ["bundle"],
  input: z.strictObject({
    bundle: slug,
    reason: requestLine(160),
    minutes,
    device,
    machine: requestLine(120),
    task: taskRef.optional(),
  }),
  async handler(ctx, input) {
    const bundle = await bundleByName(ctx, input.bundle);
    if (bundle.archivedAt) conflict("Bundle is archived.");
    const personId = personOf(ctx.actor);
    if (!personId) forbidden("An active human identity is required.");
    const mode = await effectiveActionMode(ctx, "other");
    if (mode === "never") forbidden("Agent policy forbids this request.");
    const taskId = input.task ? (await getTask(ctx, input.task)).id : null;
    const run = taskId
      ? await ctx.db.query.agentRun.findFirst({
          where: and(
            eq(agentRun.taskId, taskId),
            eq(agentRun.agentId, ctx.actor.id),
            eq(agentRun.state, "running"),
          ),
        })
      : null;
    if (run?.workerId) {
      const target = await ctx.db.query.worker.findFirst({
        where: and(
          eq(worker.id, run.workerId),
          eq(worker.agentId, ctx.actor.id),
        ),
      });
      if (target?.machine !== input.machine)
        forbidden(
          "Request this run’s bundle from its registered worker machine.",
        );
    }
    const reason = requestText(input.reason);
    const automatic =
      mode === "self" &&
      bundle.lowRisk &&
      (bundle.rules[personId] ?? 0) >= input.minutes;
    const lease = {
      bundleId: bundle.id,
      scope: {
        vault: bundle.vault,
        variables: bundle.variables,
        rotationUrl: bundle.rotationUrl,
        workerId: run?.workerId ?? null,
      },
      revision: bundle.revision,
      device: input.device,
      machine: input.machine,
      minutes: input.minutes,
      personId,
      automatic,
      store: configuredStore(),
    };
    const row = await keyApproval(
      ctx,
      "bundle",
      bundle.ownerId,
      bundle.name,
      exact(bundle, lease, ctx.actor, reason, taskId, run?.id ?? null),
      reason,
      automatic,
      taskId,
      run?.id ?? null,
    );
    await ctx.audit.insert("key_lease", { id: row.id, ...lease });
    return { id: row.id, automatic, deadline: row.deadline };
  },
});
async function releaseContext(ctx: RunContext, id: string) {
  const lease = found(
    await ctx.db.query.keyLease.findFirst({ where: eq(keyLease.id, id) }),
    "Grant",
  );
  const bundle = found(
    await ctx.db.query.keyBundle.findFirst({
      where: eq(keyBundle.id, lease.bundleId),
    }),
    "Bundle",
  );
  if (personOf(ctx.actor) !== bundle.ownerId)
    forbidden("Release on the bundle owner's machine.");
  const row = found(
    await ctx.db.query.request.findFirst({ where: eq(request.id, id) }),
    "Request",
  );
  const recipient = found(
    await ctx.db.query.actor.findFirst({
      where: eq(actor.id, row.requesterId),
    }),
    "Recipient",
  );
  const owner = await ctx.db.query.actor.findFirst({
    where: eq(actor.id, bundle.ownerId),
  });
  const person = await ctx.db.query.actor.findFirst({
    where: eq(actor.id, lease.personId),
  });
  if (
    !owner ||
    owner.disabledAt ||
    !person ||
    person.disabledAt ||
    recipient.disabledAt ||
    personOf(recipient) !== lease.personId ||
    row.ownerId !== bundle.ownerId
  )
    forbidden("Grant identities have changed.");
  if (
    lease.revokedAt ||
    bundle.archivedAt ||
    bundle.revision !== lease.revision ||
    configuredStore() !== lease.store ||
    row.stoppedAt ||
    row.closedAt
  )
    conflict("Request fresh access for this bundle.");
  const mode = await effectiveActionMode(ctx, "other", recipient);
  if (
    mode === "never" ||
    (lease.automatic &&
      (mode !== "self" ||
        !bundle.lowRisk ||
        (bundle.rules[lease.personId] ?? 0) < lease.minutes))
  )
    forbidden("Current policy does not allow release.");
  if (
    row.runId &&
    !(await ctx.db.query.agentRun.findFirst({
      where: and(
        eq(agentRun.id, row.runId),
        lease.scope.workerId
          ? eq(agentRun.workerId, lease.scope.workerId)
          : isNull(agentRun.workerId),
        isNull(agentRun.cancelRequestedAt),
        gt(agentRun.leaseUntil, ctx.now.toISOString()),
        gt(agentRun.deadline, ctx.now.toISOString()),
        eq(agentRun.state, "running"),
        eq(agentRun.agentId, recipient.id),
      ),
    }))
  )
    conflict("The associated run ended.");
  return { lease, bundle, row, recipient };
}
const reserve = defineOp({
  name: "key.reserve",
  kind: "write",
  summary: "Consume exact approval once before minting on the owner's machine.",
  positional: ["id"],
  input: z.strictObject({
    id: recordId,
    provider: z.enum(["fake", "1password"]).optional(),
  }),
  async handler(ctx, { id, provider }) {
    const { lease, bundle, row, recipient } = await releaseContext(ctx, id);
    if (provider && provider !== lease.store)
      conflict("Configure the same key store as the workspace.");
    if ((await effectiveActionMode(ctx, "other")) === "never")
      forbidden("Your action policy forbids release.");
    const values = exact(
      bundle,
      lease,
      recipient,
      row.question.activity,
      row.taskId,
      row.runId,
    );
    await consumeRequestApproval(
      { ...ctx, actor: recipient },
      id,
      {
        kind: "other",
        target: `Schlüssel: ${bundle.name}`,
        values: Object.entries(values).map(([name, value]) => ({
          name,
          value,
        })),
      },
      "bundle",
    );
    const expiresAt = new Date(+ctx.now + lease.minutes * 60000).toISOString();
    await ctx.audit.update("key_lease", lease, { expiresAt });
    return {
      id,
      device: lease.device,
      vault: bundle.vault,
      store: lease.store,
      expiresAt,
      minutes: lease.minutes,
    };
  },
});
const deliver = defineOp({
  name: "key.deliver",
  kind: "write",
  summary: "Owner-side encrypted device envelope for an approved grant.",
  input: z.strictObject({
    id: recordId,
    envelope: z
      .string()
      .max(16384)
      .regex(/^[\w-]+\.\.[\w-]+\.[\w-]+\.[\w-]+$/),
  }),
  async handler(ctx, { id, envelope }) {
    const { lease, row } = await releaseContext(ctx, id);
    if (
      !row.consumedAt ||
      !lease.expiresAt ||
      Date.parse(lease.expiresAt) <= +ctx.now ||
      lease.releasedAt
    )
      conflict("Grant is unavailable.");
    const secretRef = await sealCredential(ctx, row, envelope);
    await ctx.audit.update("request", row, { secretRef }, true);
    await ctx.audit.update("key_lease", lease, {
      releasedAt: ctx.now.toISOString(),
    });
    return { id, expiresAt: lease.expiresAt };
  },
});
const pickup = defineOp({
  name: "key.pickup",
  kind: "read",
  summary: "Find a released device-bound envelope for local injection.",
  positional: ["bundle"],
  input: z.strictObject({ bundle: slug, device }),
  async handler(ctx, input) {
    return activeDeviceGrant(ctx, input);
  },
});
const leases = defineOp({
  name: "key.leases",
  kind: "read",
  summary: "List grant decisions, deadlines, cleanup and delivery state.",
  input: z.strictObject({ bundle: slug.optional() }),
  async handler(ctx, input) {
    return ctx.db
      .select({
        lease: keyLease,
        bundle: keyBundle.name,
        variables: keyBundle.variables,
        vault: keyBundle.vault,
        revision: keyBundle.revision,
        archivedAt: keyBundle.archivedAt,
        requesterId: request.requesterId,
        reason: sql<string | null>`${request.question}->>'activity'`,
        approvalDeadline: request.deadline,
        taskId: request.taskId,
        runId: request.runId,
        verdict: request.verdict,
        ref: request.secretRef,
      })
      .from(keyLease)
      .leftJoin(request, eq(request.id, keyLease.id))
      .innerJoin(keyBundle, eq(keyBundle.id, keyLease.bundleId))
      .where(
        and(
          or(
            eq(request.requesterId, ctx.actor.id),
            eq(keyBundle.ownerId, personOf(ctx.actor) ?? ctx.actor.id),
          ),
          input.bundle ? eq(keyBundle.name, input.bundle) : undefined,
        ),
      )
      .orderBy(desc(keyLease.createdAt));
  },
});
export async function expireKeyLeases(ctx: RunContext) {
  const rows = await ctx.db
    .select({
      lease: keyLease,
      owner: keyBundle.ownerId,
      disabledAt: actor.disabledAt,
    })
    .from(keyLease)
    .innerJoin(keyBundle, eq(keyBundle.id, keyLease.bundleId))
    .innerJoin(actor, eq(actor.id, keyBundle.ownerId))
    .where(
      and(
        lte(keyLease.expiresAt, ctx.now.toISOString()),
        isNull(keyLease.remindedAt),
      ),
    )
    .limit(100);
  for (const { lease, owner, disabledAt } of rows) {
    await ctx.audit.update("key_lease", lease, {
      remindedAt: ctx.now.toISOString(),
    });
    if (!disabledAt) {
      const reminder = await ctx.audit.insert("request", {
        ownerId: owner,
        requesterId: owner,
        action: { where: lease.store },
        question: {
          question: `Zugriff abgelaufen: Konto zack-${lease.id} entfernen.`,
          activity: "Das Lesekonto im Schlüsselspeicher widerrufen.",
          blocker: "",
          options: [],
          recommended: "",
          reason: "",
          fallback: "Die Bereinigung bleibt im Zugriffsverlauf sichtbar.",
        },
        deadline: new Date(+ctx.now + 7 * 86400000).toISOString(),
      });
      await notifyOwner(ctx, reminder);
    }
    await ctx.audit.flush(
      "Expired a bundle grant and recorded service account cleanup.",
    );
  }
}
export const keyOps = [
  ...bundleOps,
  ask,
  reserve,
  deliver,
  pickup,
  leases,
  ...sshOps,
] as const;
