import { and, eq, isNull, type SQLWrapper, sql } from "drizzle-orm";
import { isAreaOn } from "../areas.ts";
import type { Db } from "../db/index.ts";
import { actor, agentConnection, apiToken } from "../db/schema.ts";
import type { Actor, OpContext } from "./define.ts";
import { readyWorker } from "./handoff-work.ts";
import { personalName, personOf } from "./key-bundles.ts";
import { canSeeRequestTask } from "./request-access.ts";

/**
 * Who receives what an agent did, and what they may learn from it. Fan-out
 * signals, thread replies, related keys and the agent directory all ask
 * here, per recipient.
 */

const connectionWindowMs = 30 * 60_000;

/**
 * Reachable for routing: a ready worker, or a token or an OAuth connection
 * used in the last 30 minutes.
 */
export function recentlyConnected(
  ctx: Pick<OpContext, "now">,
  agentId: SQLWrapper,
) {
  const cutoff = new Date(+ctx.now - connectionWindowMs).toISOString();
  return sql<boolean>`(${readyWorker(ctx, agentId)} or exists (
    select 1 from ${apiToken} where ${apiToken.actorId} = ${agentId}
      and ${apiToken.revokedAt} is null and ${apiToken.lastUsedAt} >= ${cutoff}
  ) or exists (
    select 1 from ${agentConnection} where ${agentConnection.agentId} = ${agentId}
      and ${agentConnection.issuedAt} is not null and ${agentConnection.revokedAt} is null
      and (${agentConnection.expiresAt} is null or ${agentConnection.expiresAt} > ${ctx.now.toISOString()})
      and ${agentConnection.lastUsedAt} >= ${cutoff}
  ))`;
}

/**
 * The active recipient: an actor that is neither disabled nor removed and,
 * where routing needs it, reachable now. Signals go only to one.
 */
export async function activeRecipient(
  ctx: { db: Db; now: Date },
  id: string,
  { reachable = false } = {},
) {
  const [row] = await ctx.db
    .select()
    .from(actor)
    .where(
      and(
        eq(actor.id, id),
        isNull(actor.disabledAt),
        isNull(actor.removedAt),
        reachable ? recentlyConnected(ctx, actor.id) : undefined,
      ),
    );
  return row;
}

/**
 * A key reference as its writer meant it: `personal` is the writer's own
 * collection, a bare NAME names no collection.
 */
export function storedKeyRef(ref: string, writer: string | null) {
  const at = ref.indexOf("/");
  if (at < 0) return { collection: null, name: ref };
  const collection = ref.slice(0, at);
  return {
    collection:
      collection === "personal" && writer ? personalName(writer) : collection,
    name: ref.slice(at + 1),
  };
}

/** The same key as this recipient would name it. */
export function keyRefFor(
  recipient: Actor,
  collection: string | null,
  name: string,
) {
  if (!collection) return name;
  const own = personOf(recipient);
  return own && collection === personalName(own)
    ? `personal/${name}`
    : `${collection}/${name}`;
}

/**
 * May this recipient learn about this key or task? A key needs Keys on and
 * a collection the recipient sees (another person's personal one never; a
 * bare name only from its own person's agents); a task needs task
 * visibility; a run needs Runner on.
 */
export async function mayLearn(
  db: Db,
  recipient: Actor,
  about: {
    key?: { collection: string | null; writer: string | null };
    taskId?: string | null;
    run?: boolean;
  },
) {
  if (about.key) {
    if (!(await isAreaOn(db, "keys"))) return false;
    const own = personOf(recipient);
    const { collection, writer } = about.key;
    const visible =
      collection === null
        ? !!own && own === writer
        : !collection.startsWith("personal-") ||
          (!!own && collection === personalName(own));
    if (!visible) return false;
  }
  if (about.run && !(await isAreaOn(db, "runner"))) return false;
  if (about.taskId)
    return canSeeRequestTask(
      { db, actor: recipient } as OpContext,
      about.taskId,
    );
  return true;
}
