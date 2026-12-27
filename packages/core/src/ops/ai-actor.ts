import { randomUUID } from "node:crypto";
import { eq, sql } from "drizzle-orm";
import { handleTaken } from "../agent-handles.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { agentAlias } from "../db/schema-ours.ts";
import type { Audit } from "../events.ts";

const systemHandle = "zack-ai";
const systemName = "Zack AI";
/** Accept both spellings, including an old writer's first job after migration. */
export const aiIdentity = sql`(${s.actor.kind} = 'agent' and ${s.actor.name} in (${systemName}, 'Zack KI') and ${s.actor.ownerId} is null)`;

/** The caller holds the workspace write lock through creation and reservation. */
export async function ensureAiActor(db: Db, audit: Audit) {
  const [existing] = await db.select().from(s.actor).where(aiIdentity).limit(1);
  if (existing?.name === systemName) return existing;
  const taken =
    existing?.handle !== systemHandle && (await handleTaken(db, systemHandle));
  const handle = taken ? `${systemHandle}-${randomUUID()}` : systemHandle;
  if (existing) {
    const [renamed] = await db
      .update(s.actor)
      .set({ handle, name: systemName })
      .where(eq(s.actor.id, existing.id))
      .returning();
    return renamed;
  }
  const created = await audit.insert("actor", {
    handle,
    name: systemName,
    kind: "agent",
  });
  if (!(await handleTaken(db, "zack-ki")))
    await db
      .insert(agentAlias)
      .values({ handle: "zack-ki", agentId: created.id });
  await audit.flush("Set up the AI author.");
  return created;
}
