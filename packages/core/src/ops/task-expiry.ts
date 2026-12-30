import { and, eq, isNotNull, isNull } from "drizzle-orm";
import { z } from "zod";
import { asServer } from "../acl/identity.ts";
import { ownerInPerson } from "../acl/rights.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { taskExpiry, taskExpiryId } from "../db/schema-ours.ts";
import { conflict, forbidden } from "../errors.ts";
import { defineOp, type RunContext } from "./define.ts";
import { daysAfter, stamp } from "./fields.ts";

/**
 * The workspace's choice whether drafts and backlog tasks end by themselves.
 * While they never do, the database keeps every `expiresAt` empty (migration
 * 0032), so whatever shows or offers an expiry by that date is silent too.
 */
async function read(db: Db) {
  const [row] = await db
    .select({ never: taskExpiry.never, since: taskExpiry.since })
    .from(taskExpiry)
    .where(eq(taskExpiry.id, taskExpiryId));
  return row ?? { never: false, since: null };
}

export const tasksNeverExpire = async (db: Db) => (await read(db)).never;

/** Part of `me`; nothing where tasks expire, as in a workspace of the author's. */
export const expiryOfMe = async (db: Db) =>
  (await tasksNeverExpire(db)) ? { tasksNeverExpire: true } : {};

/** Open cards that ask about an end which does not come any more. */
async function clearCards(ctx: RunContext) {
  const cards = await ctx.db
    .select()
    .from(s.inboxItem)
    .where(and(eq(s.inboxItem.kind, "expiry"), isNull(s.inboxItem.clearedAt)));
  for (const card of cards) {
    await ctx.audit.update("inbox_item", card, {
      clearedAt: stamp(ctx),
      action: "never_expires",
    });
    await ctx.audit.flush("Cleared an expiry notice: tasks never expire.");
  }
}

/** A backlog task without a due day and without a date gets a full period from now. */
const startPeriod = (ctx: RunContext) =>
  ctx.db
    .update(s.task)
    .set({ expiresAt: daysAfter(ctx.now, 7).toISOString() })
    .where(
      and(
        eq(s.task.status, "backlog"),
        isNull(s.task.dueOn),
        isNull(s.task.expiresAt),
      ),
    );

/**
 * For the sweep: tells whether something may have ended after a period of
 * `days`. Never while the switch is on, and not before a full period has
 * passed since it was turned off again, however old the task is.
 */
export async function sweepExpiry(ctx: RunContext) {
  const { never, since } = await read(ctx.db);
  if (never) await asServer(ctx.db, () => clearCards(ctx));
  // An undo can bring back a backlog task from the time without dates.
  else if (since) await asServer(ctx.db, () => startPeriod(ctx));
  return (days: number) =>
    !never && (!since || new Date(since) <= daysAfter(ctx.now, -days));
}

function ownerOnly(ctx: RunContext) {
  if (!ownerInPerson(ctx))
    forbidden(
      "Only a workspace owner can decide whether tasks expire here.",
      "Ask a workspace owner to do this in Zack under Settings, Tasks.",
    );
}

async function change(ctx: RunContext, never: boolean, revertsId?: string) {
  const before = await tasksNeverExpire(ctx.db);
  if (before === never) return;
  const values = { never, since: never ? null : stamp(ctx) };
  await ctx.db
    .insert(taskExpiry)
    .values({ id: taskExpiryId, ...values })
    .onConflictDoUpdate({ target: taskExpiry.id, set: values });
  await asServer(ctx.db, async () => {
    if (!never) return startPeriod(ctx);
    await ctx.db
      .update(s.task)
      .set({ expiresAt: null })
      .where(isNotNull(s.task.expiresAt));
    await clearCards(ctx);
  });
  // Our table is not among the author's audited ones, so the entry is written here.
  const entry = {
    entity: "workspace_settings" as const,
    id: taskExpiryId,
    before: { tasksNeverExpire: before },
    after: { tasksNeverExpire: never },
  };
  const op = revertsId ? "history.revert" : "task.expiry";
  const [row] = await ctx.db
    .insert(s.event)
    .values({
      at: stamp(ctx),
      actorId: ctx.actor.id,
      via: ctx.via,
      op,
      entity: entry.entity,
      entityId: entry.id,
      before: entry.before,
      after: entry.after,
      changes: [entry],
      summary: never
        ? "Turned off the expiry of tasks."
        : "Turned on the expiry of tasks.",
      revertsId,
    })
    .returning({ id: s.event.id });
  // First, so the answer names this entry before those of the cards.
  ctx.audit.eventIds.unshift(row.id);
  ctx.audit.events.push({
    entity: entry.entity,
    id: entry.id,
    op,
    actorId: ctx.actor.id,
  });
  return row.id;
}

/** Called by `history.revert`. */
export async function undoTaskExpiry(
  ctx: RunContext,
  event: typeof s.event.$inferSelect,
) {
  ownerOnly(ctx);
  const [undone] = await ctx.db
    .select({ id: s.event.id })
    .from(s.event)
    .where(eq(s.event.revertsId, event.id));
  if (undone) conflict("This event has already been reverted.");
  const id = await change(ctx, !!event.before?.tasksNeverExpire, event.id);
  if (!id) conflict("There is nothing to undo.");
  return id;
}

const set = defineOp({
  name: "task.expiry",
  mcp: "code-only",
  summary:
    "Workspace owner only. Choose whether drafts and backlog tasks without a due date move to the trash by themselves (never: false, the default) or stay until somebody removes them (never: true).",
  kind: "write",
  input: z.strictObject({
    never: z
      .boolean()
      .describe(
        "true: nothing expires. false: tasks expire again, each after a full new period from now.",
      ),
  }),
  async handler(ctx, { never }) {
    ownerOnly(ctx);
    await change(ctx, never);
    return { never };
  },
});

export const taskExpiryOps = [set] as const;
