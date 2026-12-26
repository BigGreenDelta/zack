import { desc, eq } from "drizzle-orm";
import { z } from "zod";
import { ownerInPerson, workspaceOwners } from "../acl/rights.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { agentRules, agentRulesId } from "../db/schema-ours.ts";
import { conflict, forbidden } from "../errors.ts";
import { fieldLimits } from "../text-limits.ts";
import { defineOp, type RunContext } from "./define.ts";

export async function readAgentRules(db: Db) {
  const [row] = await db
    .select({ text: agentRules.text })
    .from(agentRules)
    .where(eq(agentRules.id, agentRulesId));
  return row?.text ?? "";
}

/**
 * Every agent follows this text, so no token changes it, not even one of the
 * owner's: only the app the owner is signed in to.
 */
export function ownerInApp(ctx: RunContext) {
  if (!ownerInPerson(ctx) || (ctx.via !== "ui" && !ctx.app))
    forbidden(
      "Only a workspace owner can see and change the rules for agents here, signed in to Zack.",
      "Ask a workspace owner to do this in Zack under Settings, Workspace.",
    );
}

/** Stores the text and its history entry, which `history.revert` can undo. */
async function change(ctx: RunContext, text: string, revertsId?: string) {
  const before = await readAgentRules(ctx.db);
  if (before === text) return;
  await ctx.db
    .insert(agentRules)
    .values({ id: agentRulesId, text })
    .onConflictDoUpdate({ target: agentRules.id, set: { text } });
  const entry = {
    entity: "workspace_settings" as const,
    id: agentRulesId,
    before: { agentRules: before },
    after: { agentRules: text },
  };
  const op = revertsId ? "history.revert" : "agent.rules";
  const audience = await workspaceOwners(ctx.db);
  const [row] = await ctx.db
    .insert(s.event)
    .values({
      at: ctx.now.toISOString(),
      actorId: ctx.actor.id,
      via: ctx.via,
      op,
      entity: entry.entity,
      entityId: entry.id,
      before: entry.before,
      after: entry.after,
      changes: [entry],
      summary: revertsId
        ? "Reverted agent.rules."
        : "Changed the workspace's rules for agents.",
      revertsId,
      audience,
    })
    .returning({ id: s.event.id });
  ctx.audit.eventIds.push(row.id);
  ctx.audit.events.push({
    entity: entry.entity,
    id: entry.id,
    op,
    actorId: ctx.actor.id,
    audience,
  });
  return row.id;
}

/** Called by `history.revert`; our table is not among the author's audited ones. */
export async function undoAgentRules(
  ctx: RunContext,
  event: typeof s.event.$inferSelect,
) {
  ownerInApp(ctx);
  if (event.after?.agentRules !== (await readAgentRules(ctx.db)))
    conflict(
      "The rules for agents changed after this. Undo the newer change first.",
    );
  const [undone] = await ctx.db
    .select({ id: s.event.id })
    .from(s.event)
    .where(eq(s.event.revertsId, event.id));
  if (undone) conflict("This event has already been reverted.");
  const id = await change(
    ctx,
    String(event.before?.agentRules ?? ""),
    event.id,
  );
  if (!id) conflict("There is nothing to undo.");
  return id;
}

export const rules = defineOp({
  name: "agent.rules",
  mcp: "code-only",
  summary:
    "Workspace owner only, in the signed-in app. Show the workspace's own rules for agents, or change them with text. Every agent reads them with its manual.",
  kind: "write",
  input: z.strictObject({
    text: z
      .string()
      .transform((text) =>
        text
          .replace(/\r\n?/g, "\n")
          // Control characters except line breaks and tabs.
          .replace(/[^\P{Cc}\n\t]/gu, "")
          .trim(),
      )
      .pipe(z.string().max(fieldLimits.agentRules))
      .optional()
      .describe(
        `Plain text or Markdown, at most ${fieldLimits.agentRules} characters. Empty for no rules.`,
      ),
    replaces: z
      .string()
      .optional()
      .describe(
        "The rules as you read them before the change. Refused with a conflict if they are different by now.",
      ),
  }),
  async handler(ctx, { text, replaces }) {
    ownerInApp(ctx);
    if (text !== undefined) {
      const now = await readAgentRules(ctx.db);
      if (replaces !== undefined && now !== replaces && now !== text)
        conflict("The rules for agents changed since you read them.");
      await change(ctx, text);
    }
    const [latest] = await ctx.db
      .select({ at: s.event.at })
      .from(s.event)
      .where(eq(s.event.entityId, agentRulesId))
      .orderBy(desc(s.event.at))
      .limit(1);
    return {
      text: await readAgentRules(ctx.db),
      publishedAt: latest?.at ?? null,
    };
  },
});

export const agentRulesOps = [rules] as const;
