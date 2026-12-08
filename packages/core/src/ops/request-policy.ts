import { and, eq, isNull } from "drizzle-orm";
import { z } from "zod";
import {
  type ActionMode,
  actor,
  type RequestActionKind,
  requestActionKinds,
} from "../db/schema.ts";
import { forbidden, found } from "../errors.ts";
import { defineOp, type OpContext } from "./define.ts";
import { actorRef } from "./fields.ts";

export const actionKind = z.enum(requestActionKinds);
const mode = z.enum(["self", "approval", "never"]);

export function actionMode(
  actor: Pick<OpContext["actor"], "actionPolicy">,
  kind: RequestActionKind,
) {
  return (
    actor.actionPolicy?.[kind] ??
    (
      {
        "move-money": "never",
        "send-external": "approval",
        delete: "approval",
        other: "approval",
        "run-task": "self",
      } satisfies Record<RequestActionKind, ActionMode>
    )[kind]
  );
}

export const setActionPolicy = defineOp({
  name: "agent.action-policy",
  kind: "write",
  summary: "As owner, set one action category to self, approval, or never.",
  positional: ["agent", "actionKind", "mode"],
  input: z.strictObject({ agent: actorRef, actionKind, mode }),
  async handler(ctx, input) {
    if (ctx.actor.kind !== "human")
      forbidden("Only a human can manage agent action policy.");
    const [target] = await ctx.db
      .select()
      .from(actor)
      .where(
        and(
          eq(actor.handle, input.agent),
          eq(actor.ownerId, ctx.actor.id),
          eq(actor.kind, "agent"),
          isNull(actor.disabledAt),
        ),
      );
    const current = found(target, "Owned agent");
    const actionPolicy = {
      ...current.actionPolicy,
      [input.actionKind]: input.mode,
    };
    await ctx.audit.update("actor", current, { actionPolicy });
    return { agent: input.agent, actionPolicy };
  },
});
