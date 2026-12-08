import { and, desc, eq, gte, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import type { AiJob, AiTier } from "./jobs.ts";
import { workspaceSettings } from "./models.ts";
import { noticeOwners } from "./notice.ts";
import { costMicros, priceOf, type TokenUsage } from "./prices.ts";

/** Share of the budget after which the owner is told once per month. */
export const softShare = 0.8;
const zone = () => process.env.ZACK_TZ ?? "Europe/Berlin";

/** Start of the calendar month in the workspace time zone. */
export function monthStart(now: Date) {
  return sql`(date_trunc('month', ${now.toISOString()}::timestamptz at time zone ${zone()}) at time zone ${zone()})`;
}
export function monthKey(now: Date) {
  return new Intl.DateTimeFormat("sv-SE", {
    timeZone: zone(),
    year: "numeric",
    month: "2-digit",
  }).format(now);
}

export function dollars(micros: number) {
  return `${(micros / 1_000_000).toFixed(2).replace(".", ",")} $`;
}

/** Spent this month in micro-dollars, running calls at their upper bound. */
export async function spentThisMonth(db: Db, now: Date) {
  const [row] = await db
    .select({
      micros: sql<number>`coalesce(sum(${s.aiUsage.costMicros}), 0)`.mapWith(
        Number,
      ),
    })
    .from(s.aiUsage)
    .where(gte(s.aiUsage.at, monthStart(now)));
  return row?.micros ?? 0;
}

export function budgetExhausted(spent: number, budgetCents: number) {
  return `Das KI-Budget für diesen Monat ist aufgebraucht (${dollars(spent)} von ${dollars(budgetCents * 10_000)}). Der Inhaber kann es in den Einstellungen erhöhen.`;
}

export type Reservation = { id: string; micros: number };

/**
 * Reserves the upper-bound cost of one call. Reservations are taken one at a
 * time under a lock, and a running call counts with its upper bound, so jobs
 * in parallel can never spend more than the budget together. Returns the
 * German reason when the budget does not cover the call.
 */
export async function reserve(
  db: Db,
  {
    job,
    tier,
    model,
    micros,
    sourceId,
    now,
  }: {
    job: AiJob;
    tier: AiTier;
    model: string;
    micros: number;
    sourceId?: string;
    now: Date;
  },
): Promise<Reservation | { refused: string }> {
  const outcome = await db.transaction(
    async (tx): Promise<Reservation | { refused: string }> => {
      await tx.execute(sql`select pg_advisory_xact_lock(60217010)`);
      const { aiBudgetCents } = await workspaceSettings(tx);
      const spent = await spentThisMonth(tx, now);
      if (spent + micros > aiBudgetCents * 10_000)
        return { refused: budgetExhausted(spent, aiBudgetCents) };
      const [row] = await tx
        .insert(s.aiUsage)
        .values({
          at: now.toISOString(),
          job,
          tier,
          model,
          costMicros: micros,
          priceKnown: priceOf(model).known,
          sourceId,
        })
        .returning({ id: s.aiUsage.id });
      return { id: row.id, micros };
    },
  );
  if ("refused" in outcome) {
    await tellOnce(db, now, "hard", outcome.refused);
    return { refused: outcome.refused };
  }
  return outcome;
}

/** Replaces a reservation with what the call really cost. */
export async function settle(
  db: Db,
  reservation: Reservation,
  {
    model,
    usage,
    batch = false,
    failed = false,
    now,
  }: {
    model: string;
    usage?: TokenUsage;
    batch?: boolean;
    failed?: boolean;
    now: Date;
  },
) {
  const cost = usage ? costMicros(model, usage, batch) : 0;
  await db
    .update(s.aiUsage)
    .set({
      model,
      status: failed ? "failed" : "done",
      inputTokens: usage?.input_tokens ?? 0,
      cacheReadTokens: usage?.cache_read_input_tokens ?? 0,
      cacheWriteTokens: usage?.cache_creation_input_tokens ?? 0,
      outputTokens: usage?.output_tokens ?? 0,
      costMicros: cost,
      priceKnown: priceOf(model).known,
    })
    .where(eq(s.aiUsage.id, reservation.id));
  const { aiBudgetCents } = await workspaceSettings(db);
  const spent = await spentThisMonth(db, now);
  if (aiBudgetCents > 0 && spent >= aiBudgetCents * 10_000 * softShare)
    await tellOnce(
      db,
      now,
      "soft",
      `Zack hat diesen Monat ${dollars(spent)} von ${dollars(aiBudgetCents * 10_000)} KI-Budget verbraucht. Danach laufen Auswertungen ohne KI weiter.`,
    );
  return cost;
}

/** One notice per kind and month. */
async function tellOnce(
  db: Db,
  now: Date,
  kind: "soft" | "hard",
  text: string,
) {
  const month = monthKey(now);
  const claimed = await db
    .update(s.workspaceSetting)
    .set({
      aiNotices: sql`${s.workspaceSetting.aiNotices} || jsonb_build_object(${kind}::text, ${month}::text)`,
    })
    .where(
      and(
        eq(s.workspaceSetting.id, s.workspaceSettingId),
        sql`coalesce(${s.workspaceSetting.aiNotices}->>${kind}::text, '') <> ${month}`,
      ),
    )
    .returning({ id: s.workspaceSetting.id });
  if (claimed.length) await noticeOwners(db, text, now);
}

/** This month's spend per job, most expensive first. */
export async function spendByJob(db: Db, now: Date) {
  return db
    .select({
      job: s.aiUsage.job,
      tier: sql<AiTier>`max(${s.aiUsage.tier})`,
      calls:
        sql<number>`count(*) filter (where ${s.aiUsage.status} = 'done')`.mapWith(
          Number,
        ),
      failed:
        sql<number>`count(*) filter (where ${s.aiUsage.status} = 'failed')`.mapWith(
          Number,
        ),
      micros: sql<number>`sum(${s.aiUsage.costMicros})`.mapWith(Number),
      models: sql<string[]>`array_agg(distinct ${s.aiUsage.model})`,
      unknownPrice: sql<boolean>`bool_or(not ${s.aiUsage.priceKnown})`,
    })
    .from(s.aiUsage)
    .where(gte(s.aiUsage.at, monthStart(now)))
    .groupBy(s.aiUsage.job)
    .orderBy(desc(sql`sum(${s.aiUsage.costMicros})`));
}
