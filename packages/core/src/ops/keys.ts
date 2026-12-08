import { and, desc, eq, isNull, lte, or } from "drizzle-orm";
import { z } from "zod";
import { keyBundle, keyLease } from "../db/schema.ts";
import { forbidden, found } from "../errors.ts";
import { defineOp, type RunContext } from "./define.ts";
import { recordId, slug } from "./fields.ts";
import { bundleOps } from "./key-bundles.ts";
import { fetchKeys } from "./key-pickup.ts";
import { ask, orderStatus } from "./key-reviews.ts";
import { sshOps } from "./key-ssh.ts";
import { valueOps } from "./key-values.ts";
import { notifyOwner } from "./requests.ts";

async function rotationReminder(
  ctx: RunContext,
  bundle: typeof keyBundle.$inferSelect,
  names: string[],
) {
  if (!names.length) return;
  const reminder = await ctx.audit.insert("request", {
    ownerId: bundle.ownerId,
    requesterId: bundle.ownerId,
    action: { where: bundle.rotationUrl ?? bundle.name },
    question: {
      question: `Zugriff auf ${bundle.name} beendet`,
      activity: `Beim Anbieter wechseln: ${names.join(", ")}.`,
      blocker: "",
      options: [],
      recommended: "",
      reason: "Diese Werte wurden abgerufen.",
      fallback: "Die Namen stehen im Zugriffsverlauf.",
    },
    deadline: new Date(+ctx.now + 7 * 86400000).toISOString(),
  });
  await notifyOwner(ctx, reminder);
}

const leases = defineOp({
  name: "key.leases",
  mcp: "code-only",
  kind: "read",
  summary: "List visible requests, decisions, time limits and fetched names.",
  input: z.strictObject({ bundle: slug.optional() }),
  async handler(ctx, i) {
    return ctx.db
      .select({
        lease: keyLease,
        bundle: keyBundle.name,
        rotationUrl: keyBundle.rotationUrl,
      })
      .from(keyLease)
      .innerJoin(keyBundle, eq(keyBundle.id, keyLease.bundleId))
      .where(
        and(
          or(
            eq(keyLease.requesterId, ctx.actor.id),
            eq(keyLease.personId, ctx.actor.id),
            and(
              eq(keyLease.vouched, true),
              eq(keyBundle.ownerId, ctx.actor.id),
            ),
          ),
          i.bundle ? eq(keyBundle.name, i.bundle) : undefined,
        ),
      )
      .orderBy(desc(keyLease.createdAt));
  },
});
const end = defineOp({
  name: "key.end",
  mcp: "code-only",
  kind: "write",
  summary:
    "End a single grant now and identify fetched names to rotate at their provider.",
  positional: ["id"],
  input: z.strictObject({ id: recordId }),
  async handler(ctx, { id }) {
    const row = found(
      await ctx.db.query.keyLease.findFirst({ where: eq(keyLease.id, id) }),
      "Grant",
    );
    const b = found(
      await ctx.db.query.keyBundle.findFirst({
        where: eq(keyBundle.id, row.bundleId),
      }),
      "Bundle",
    );
    if (
      ctx.actor.kind !== "human" ||
      (b.ownerId !== ctx.actor.id && row.personId !== ctx.actor.id)
    )
      forbidden("Only the person or bundle owner may end this grant.");
    if (!row.revokedAt) {
      await ctx.audit.update("key_lease", row, {
        revokedAt: ctx.now.toISOString(),
        remindedAt: ctx.now.toISOString(),
      });
      if (ctx.actor.id !== b.ownerId)
        await rotationReminder(ctx, b, row.fetched);
    }
    return { rotate: row.fetched, rotationUrl: b.rotationUrl };
  },
});
export async function expireKeyLeases(ctx: RunContext) {
  const expired = await ctx.db
    .select()
    .from(keyLease)
    .where(
      and(
        lte(keyLease.expiresAt, ctx.now.toISOString()),
        isNull(keyLease.remindedAt),
      ),
    )
    .limit(100);
  for (const row of expired) {
    await ctx.audit.update("key_lease", row, {
      remindedAt: ctx.now.toISOString(),
    });
    if (!row.revokedAt && row.fetched.length) {
      const b = await ctx.db.query.keyBundle.findFirst({
        where: eq(keyBundle.id, row.bundleId),
      });
      if (b) await rotationReminder(ctx, b, row.fetched);
    }
    await ctx.audit.flush(
      "Key grant expired. Fetched names are recorded for rotation.",
    );
  }
}
export const keyOps = [
  ...bundleOps,
  ...valueOps,
  ask,
  orderStatus,
  fetchKeys,
  end,
  leases,
  ...sshOps,
] as const;
