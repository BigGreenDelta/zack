import { and, eq, inArray, isNull, sql } from "drizzle-orm";
import { mayEdit } from "../acl/recipients.ts";
import type { Db } from "../db/index.ts";
import { actor } from "../db/schema.ts";
import { textDraft as d } from "../db/schema-ours.ts";
import type { OpContext } from "./define.ts";

type Draft = typeof d.$inferSelect;

/** The agent's projects can only narrow its person's rights (acl.levels). */
const eligible = (row: Draft) =>
  and(
    eq(actor.kind, "agent"),
    isNull(actor.disabledAt),
    process.env.ZACK_ACL === "off"
      ? undefined
      : sql`acl.may(${actor.id}, ${row.docId ? "doc" : "task"}, ${row.docId ?? row.taskId}, 2)`,
  );

export async function draftHelpers(ctx: OpContext, row: Draft) {
  if (!row.docId && !row.taskId) return [];
  const agents = await ctx.db
    .select({ id: actor.id, handle: actor.handle })
    .from(actor)
    .where(and(eq(actor.ownerId, ctx.actor.id), eligible(row)));
  return agents.map(({ id, handle }) => ({
    handle,
    invited:
      row.helpFor.includes(id) && Date.parse(row.helpUntil[id]) > Date.now(),
  }));
}

/** Restoring Edit later must not revive an invitation. Also check moves. */
export async function revokeLostHelp(db: Db, row: Draft) {
  const agents = await db
    .select({ id: actor.id, owner: actor.ownerId })
    .from(actor)
    .where(and(inArray(actor.id, row.helpFor), eligible(row)));
  const helpUntil: Record<string, string> = {};
  const id = row.docId ?? row.taskId;
  if (!id) return;
  for (const agent of agents) {
    if (
      agent.owner &&
      (await mayEdit(db, agent.owner, row.docId ? "doc" : "task", id))
    )
      helpUntil[agent.id] = row.helpUntil[agent.id];
  }
  const helpFor = Object.keys(helpUntil);
  if (helpFor.length !== row.helpFor.length)
    await db.update(d).set({ helpFor, helpUntil }).where(eq(d.id, row.id));
}
