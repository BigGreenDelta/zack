import { eq, inArray, or } from "drizzle-orm";
import { workspaceOwners } from "../acl/rights.ts";
import type { Db } from "../db/index.ts";
import {
  agentConnection,
  type Change,
  event,
  keyLease,
  type request,
} from "../db/schema.ts";
import { signInName } from "../db/schema-ours.ts";
import { conflict, forbidden, found } from "../errors.ts";
import type { OpContext, RunContext } from "./define.ts";
import { human } from "./fields.ts";

export async function manage(ctx: OpContext, id: string) {
  human(ctx);
  const [row] = await ctx.db
    .select()
    .from(agentConnection)
    .where(eq(agentConnection.id, id))
    .for("update");
  const connection = found(row, "Connection");
  if (connection.ownerId !== ctx.actor.id && ctx.actor.role !== "owner")
    forbidden(
      "Only the person who approved it or the workspace owner can change this connection.",
    );
  return connection;
}

export async function labelFor(db: Db, id?: string) {
  if (!id) return null;
  const [row] = await db
    .select()
    .from(signInName)
    .where(eq(signInName.connectionId, id));
  return row?.name ?? null;
}

/** Read labels only after the caller has selected the visible destinations. */
export async function signInLabels(db: Db, ids: (string | null)[]) {
  const wanted = ids.filter((id): id is string => !!id);
  const rows = wanted.length
    ? await db
        .select()
        .from(signInName)
        .where(inArray(signInName.connectionId, wanted))
    : [];
  return new Map(rows.map((row) => [row.connectionId, row.name]));
}

export async function renameSignIn(
  ctx: RunContext,
  connection: typeof agentConnection.$inferSelect,
  name: string,
  expected?: string,
) {
  const { id, ownerId } = connection;
  if (connection.revokedAt) conflict("This connection was disconnected.");
  const before = await labelFor(ctx.db, id);
  if (expected !== undefined && expected !== before)
    conflict("This sign-in has since been renamed.");
  if (before === name) return;
  await ctx.db
    .insert(signInName)
    .values({ connectionId: id, name })
    .onConflictDoUpdate({ target: signInName.connectionId, set: { name } });
  if (ctx.audit.audience === undefined)
    ctx.audit.restrictTo([
      ...new Set([ownerId, ...(await workspaceOwners(ctx.db))]),
    ]);
  ctx.audit.signInRename({ id, ownerId }, before, name);
}

/** Undo may restore a previous personal name, never reset to the client label. */
export function canUndoRename(change: Change): change is Change & {
  before: { signInName: string };
  after: { signInName: string };
} {
  return (
    change.entity === "agent_connection" &&
    typeof change.before?.signInName === "string" &&
    typeof change.after?.signInName === "string"
  );
}

/** Never restore credentials, scopes, hooks or any other connection fields. */
export async function undoRename(ctx: RunContext, change: Change, id: string) {
  if (!canUndoRename(change))
    forbidden("Only a previous personal name can be restored.");
  const connection = await manage(ctx, change.id);
  const [previous] = await ctx.db
    .select({ id: event.id })
    .from(event)
    .where(eq(event.revertsId, id));
  if (previous) conflict("This event has already been reverted.");
  await renameSignIn(
    ctx,
    connection,
    change.before.signInName,
    change.after.signInName,
  );
  const result = await ctx.audit.flush("Reverted a sign-in rename.", id);
  return { id: found(result, "Event").id, revertsId: id };
}

/** Refresh display fields on the selected cards without changing the frozen approval. */
export async function refreshKeyNames(
  db: Db,
  rows: (typeof request.$inferSelect)[],
) {
  const cards = rows.flatMap(({ id, approval }) =>
    approval?.review?.card ? [{ id, card: approval.review.card }] : [],
  );
  if (!cards.length) return;
  const prior = cards.flatMap(({ card }) =>
    card.items.flatMap((item) => (item.prior ? [item.prior] : [])),
  );
  const names = await db
    .select({
      id: keyLease.id,
      review: keyLease.reviewId,
      name: signInName.name,
    })
    .from(keyLease)
    .innerJoin(signInName, eq(keyLease.connectionId, signInName.connectionId))
    .where(
      or(
        inArray(
          keyLease.reviewId,
          cards.map(({ id }) => id),
        ),
        inArray(
          keyLease.id,
          prior.map(({ id }) => id),
        ),
      ),
    );
  for (const { id, card } of cards) {
    const label = names.find((row) => row.review === id);
    if (label) Object.assign(card, { machine: label.name, named: true });
  }
  for (const release of prior) {
    const label = names.find((row) => row.id === release.id);
    if (label) Object.assign(release, { machine: label.name, named: true });
  }
}
