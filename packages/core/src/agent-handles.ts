import { eq, inArray, or, sql } from "drizzle-orm";
import type { Db } from "./db/index.ts";
import { actor } from "./db/schema.ts";
import { agentAlias } from "./db/schema-ours.ts";
import { found } from "./errors.ts";

/** Aliases point directly to IDs, even after multiple renames. */
export function actorHandle(handle: string | string[]) {
  const handles = Array.isArray(handle) ? handle : [handle];
  return or(
    inArray(actor.handle, handles),
    sql`${actor.id} in (select agent_id from ${agentAlias} where ${inArray(agentAlias.handle, handles)})`,
  );
}

/** Generated handles must skip reservations, even for a deleted agent. */
export async function handleTaken(db: Db, handle: string) {
  return (
    !!(await db.query.actor.findFirst({ where: eq(actor.handle, handle) })) ||
    !!(
      await db.select().from(agentAlias).where(eq(agentAlias.handle, handle))
    )[0]
  );
}

export async function agentIdFor(db: Db, handle: string) {
  const [row] = await db
    .select({ id: actor.id })
    .from(actor)
    .where(actorHandle(handle));
  return row?.id;
}

/** Chat listeners match mentions locally. Keep the handle and its aliases in one snapshot. */
export async function relayIdentity(db: Db, id: string) {
  const [row] = await db
    .select({
      id: actor.id,
      handle: actor.handle,
      name: actor.name,
      kind: actor.kind,
      aliases: sql<
        string[]
      >`array(select handle from ${agentAlias} where agent_id = ${actor.id} order by handle)`,
    })
    .from(actor)
    .where(eq(actor.id, id));
  const { aliases, ...current } = found(row, "Actor");
  return { ...current, ...(aliases.length ? { aliases } : {}) };
}
