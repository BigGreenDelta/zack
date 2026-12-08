import { eq } from "drizzle-orm";
import { actor } from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import { freezeApproval } from "./approval-action.ts";
import type { RunContext } from "./define.ts";
import {
  assertRequestTaskAvailable,
  assertRequestTaskVisible,
} from "./request-access.ts";
import { limitRequests, notifyOwner } from "./requests.ts";

export async function keyApproval(
  ctx: RunContext,
  resource: "bundle" | "ssh",
  ownerId: string,
  target: string,
  values: Record<string, string | number>,
  reason: string,
  automatic = false,
  taskId: string | null = null,
  runId: string | null = null,
) {
  await limitRequests(ctx);
  await assertRequestTaskVisible(ctx, taskId);
  await assertRequestTaskAvailable(ctx, taskId);
  const owner = await ctx.db.query.actor.findFirst({
    where: eq(actor.id, ownerId),
  });
  if (owner?.kind !== "human" || owner.disabledAt)
    forbidden("An active human owner is required.");
  await assertRequestTaskVisible({ ...ctx, actor: owner }, taskId);
  const approval = freezeApproval({
    kind: "other",
    target: `Schlüssel: ${target}`,
    values: Object.entries(values).map(([name, value]) => ({ name, value })),
  });
  const row = await ctx.audit.insert("request", {
    taskId,
    runId,
    ownerId,
    requesterId: ctx.actor.id,
    approval: { ...approval, resource },
    deadline: new Date(+ctx.now + 86400000).toISOString(),
    question: {
      question: approval.payload.target,
      activity: reason,
      blocker: "",
      options: [],
      recommended: "",
      reason: "",
      fallback: "Keine Freigabe.",
    },
    ...(automatic
      ? {
          verdict: "yes",
          answeredAt: ctx.now.toISOString(),
          decision: "standing",
          decidedAt: ctx.now.toISOString(),
        }
      : {}),
  });
  if (!automatic) await notifyOwner(ctx, row);
  return row;
}
