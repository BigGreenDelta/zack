import { eq } from "drizzle-orm";
import * as s from "../db/schema.ts";
import { conflict, forbidden, found, validation } from "../errors.ts";
import type { Actor, OpContext } from "../ops/define.ts";
import { getActor } from "../ops/fields.ts";
import { dayAt, midnight, monday, plusDays, timezone } from "./calendar.ts";

export type Entry = typeof s.timeEntry.$inferSelect;
export type Settings = typeof s.timeSettings.$inferSelect;
export type Project = typeof s.project.$inferSelect;
export type Client = typeof s.client.$inferSelect;
export type Week = typeof s.timeWeek.$inferSelect;

export async function humanActor(ctx: OpContext) {
  if (ctx.actor.kind === "human") return ctx.actor;
  const [person] = await ctx.db
    .select()
    .from(s.actor)
    .where(eq(s.actor.id, ctx.actor.ownerId ?? ctx.actor.id));
  if (person?.kind !== "human" || person.disabledAt)
    forbidden("Use an agent with an active human owner.");
  return person;
}
export const isTimeOwner = async (ctx: OpContext) =>
  (await humanActor(ctx)).role === "owner";
export async function timeOwner(ctx: OpContext) {
  if (!(await isTimeOwner(ctx)))
    forbidden("Ask the workspace owner to perform this operation.");
}
export async function subject(ctx: OpContext, handle?: string, write = false) {
  const own = await humanActor(ctx);
  const person =
    handle === undefined ? own : await getActor(ctx, handle, false);
  if (person.kind !== "human") validation("Choose the handle of a human.");
  if (write && own.id !== person.id && own.role !== "owner")
    forbidden("Ask the workspace owner to change another person's time.");
  return person;
}
export async function settings(ctx: OpContext) {
  const [row] = await ctx.db.select().from(s.timeSettings);
  return found(row, "Time settings");
}
export function rates(
  config: Settings,
  person: Actor,
  project: Project | null,
) {
  return {
    rateCents:
      project?.hourlyRateCents ??
      person.hourlyRateCents ??
      config.defaultRateCents,
    costRateCents: person.costRateCents,
  };
}
export async function entryActor(ctx: OpContext, actorId: string) {
  const [person] = await ctx.db
    .select()
    .from(s.actor)
    .where(eq(s.actor.id, actorId));
  return found(person, "Person");
}
export async function checkEditable(
  ctx: OpContext,
  entry: Pick<Entry, "actorId" | "startedAt" | "endedAt" | "invoiceRef">,
  config: Settings,
) {
  const own = await humanActor(ctx);
  if (own.role === "owner") return;
  if (own.id !== entry.actorId)
    forbidden("Ask the workspace owner to change another person's time.");
  if (entry.invoiceRef)
    conflict(
      `Time is frozen by invoice ${entry.invoiceRef}. Ask the workspace owner to edit it.`,
    );
  const zone = timezone(ctx);
  const start = Date.parse(entry.startedAt);
  const end = entry.endedAt ? Date.parse(entry.endedAt) : ctx.now.getTime();
  const day = dayAt(start, zone);
  if (config.lockedUntil && day <= config.lockedUntil)
    conflict(
      `Time is locked through ${config.lockedUntil}. Ask the workspace owner to edit it.`,
    );
  const weeks = await ctx.db.query.timeWeek.findMany({
    where: (w, { and, eq, gte, lte }) =>
      and(
        eq(w.actorId, entry.actorId),
        eq(w.state, "approved"),
        gte(w.week, monday(day)),
        lte(w.week, monday(dayAt(Math.max(start, end - 1), zone))),
      ),
  });
  if (weeks.length)
    conflict(
      `The week of ${weeks[0].week} is approved. Ask the workspace owner to reopen it.`,
    );
}
export async function linkedWeek(
  ctx: OpContext,
  actorId: string,
  startedAt: string,
) {
  const date = monday(dayAt(startedAt, timezone(ctx)));
  return (
    (
      await ctx.db.query.timeWeek.findFirst({
        where: (w, { and, eq }) =>
          and(eq(w.actorId, actorId), eq(w.week, date)),
      })
    )?.id ?? null
  );
}
export function overlapsWeek(
  entry: Entry,
  week: string,
  zone: string,
  now: Date,
) {
  const start = Date.parse(entry.startedAt);
  const end = entry.endedAt ? Date.parse(entry.endedAt) : now.getTime();
  return (
    start < midnight(plusDays(week, 7), zone) && end > midnight(week, zone)
  );
}
