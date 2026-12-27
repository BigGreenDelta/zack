import { eq, inArray, or, sql } from "drizzle-orm";
import type { Db } from "./db/index.ts";
import { actor } from "./db/schema.ts";
import { agentAlias } from "./db/schema-ours.ts";
import { found } from "./errors.ts";

export const mentionPattern = /(?<![\w@.+-])@([a-z0-9][a-z0-9-]*)(?![\w-])/gi;

/** Aliases point directly to IDs, even after multiple renames. */
export function actorHandle(handle: string | string[]) {
  const handles = Array.isArray(handle) ? handle : [handle];
  return or(
    inArray(actor.handle, handles),
    sql`${actor.id} in (select agent_id from ${agentAlias} where ${inArray(agentAlias.handle, handles)})`,
  );
}

/** A trailing hyphen is punctuation only when the full spelling is free. */
export async function mentionFallbacks(db: Db, handles: string[]) {
  const dashed = [...new Set(handles.filter((name) => name.endsWith("-")))];
  if (!dashed.length) return new Set<string>();
  const taken = await db
    .select({ handle: actor.handle })
    .from(actor)
    .where(inArray(actor.handle, dashed))
    .unionAll(
      db
        .select({ handle: agentAlias.handle })
        .from(agentAlias)
        .where(inArray(agentAlias.handle, dashed)),
    );
  const free = new Set(dashed);
  for (const row of taken) free.delete(row.handle);
  return free;
}

export function mentionName(name: string, free: Set<string>) {
  return free.has(name) ? name.replace(/-+$/, "") : name;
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
