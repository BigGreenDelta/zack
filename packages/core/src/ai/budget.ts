import { and, desc, eq, gte, sql, sum } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";

/**
 * Background model use (transcripts, meetings, voice memos) has one monthly
 * budget in US cents, the currency Anthropic bills in. A job checks the
 * budget before it starts; the call that crosses the line still finishes.
 */
export type Usage = {
  input_tokens: number;
  output_tokens: number;
  cache_read_input_tokens?: number | null;
  cache_creation_input_tokens?: number | null;
};
export type UsageRecord = { model: string; usage: Usage };

// USD per million tokens: input, output, cache read, cache write (5 minutes).
// Source: platform.claude.com/docs/en/about-claude/pricing, read 2026-12-08.
const prices: Record<string, [number, number, number, number]> = {
  "claude-opus-5-5": [4, 20, 0.2, 5],
  "claude-sonnet-5-5": [2, 10, 0.1, 2.5],
  "claude-sonnet-5": [2, 10, 0.2, 2.5],
  "claude-haiku-5-5": [0.1, 0.5, 0.01, 0.125],
};
// Unknown models are priced like Opus so the budget errs on the safe side.
const fallback = prices["claude-opus-5-5"];

/** Cost in millionths of a dollar. */
export function costMicros({ model, usage }: UsageRecord) {
  const [input, output, read, write] = prices[model] ?? fallback;
  return Math.ceil(
    usage.input_tokens * input +
      usage.output_tokens * output +
      (usage.cache_read_input_tokens ?? 0) * read +
      (usage.cache_creation_input_tokens ?? 0) * write,
  );
}

function monthStart(now: Date, tz = process.env.ZACK_TZ ?? "Europe/Berlin") {
  return sql`(date_trunc('month', ${now.toISOString()}::timestamptz at time zone ${tz}) at time zone ${tz})`;
}

export async function workspaceSettings(db: Db) {
  const [row] = await db
    .select()
    .from(s.workspaceSetting)
    .where(eq(s.workspaceSetting.id, s.workspaceSettingId));
  if (row) return row;
  const [created] = await db
    .insert(s.workspaceSetting)
    .values({})
    .onConflictDoNothing()
    .returning();
  return (
    created ??
    (
      await db
        .select()
        .from(s.workspaceSetting)
        .where(eq(s.workspaceSetting.id, s.workspaceSettingId))
    )[0]
  );
}

export async function spentThisMonth(db: Db, now: Date) {
  const [row] = await db
    .select({ micros: sum(s.aiUsage.costMicros).mapWith(Number) })
    .from(s.aiUsage)
    .where(gte(s.aiUsage.at, monthStart(now)));
  return row?.micros ?? 0;
}

export async function spendByJob(db: Db, now: Date) {
  return db
    .select({
      job: s.aiUsage.job,
      calls: sql<number>`count(*)`.mapWith(Number),
      cents: sql<number>`ceil(sum(${s.aiUsage.costMicros}) / 10000.0)`.mapWith(
        Number,
      ),
    })
    .from(s.aiUsage)
    .where(gte(s.aiUsage.at, monthStart(now)))
    .groupBy(s.aiUsage.job)
    .orderBy(desc(sql`sum(${s.aiUsage.costMicros})`));
}

/** Why background model use is not possible right now, in one German sentence. */
export async function aiUnavailable(
  db: Db,
  now: Date,
  env: NodeJS.ProcessEnv = process.env,
  hasExtractor = false,
) {
  if (!hasExtractor && !env.ANTHROPIC_API_KEY)
    return "Kein KI-Schlüssel hinterlegt (ANTHROPIC_API_KEY).";
  const { aiBudgetCents } = await workspaceSettings(db);
  const spent = await spentThisMonth(db, now);
  if (spent >= aiBudgetCents * 10_000)
    return `Das KI-Budget für diesen Monat ist aufgebraucht (${dollars(spent / 10_000)} von ${dollars(aiBudgetCents)}).`;
  return undefined;
}

export function dollars(cents: number) {
  return `${(cents / 100).toFixed(2).replace(".", ",")} $`;
}

export async function recordUsage(
  db: Db,
  job: string,
  records: UsageRecord[],
  sourceId?: string,
) {
  if (!records.length) return;
  await db.insert(s.aiUsage).values(
    records.map((record) => ({
      job,
      model: record.model,
      inputTokens:
        record.usage.input_tokens +
        (record.usage.cache_read_input_tokens ?? 0) +
        (record.usage.cache_creation_input_tokens ?? 0),
      outputTokens: record.usage.output_tokens,
      costMicros: costMicros(record),
      sourceId,
    })),
  );
}

/** Spend of the meetings processed this month, for the cost per meeting. */
export async function meetingCost(db: Db, now: Date) {
  const [row] = await db
    .select({
      meetings: sql<number>`count(distinct ${s.aiUsage.sourceId})`.mapWith(
        Number,
      ),
      micros: sum(s.aiUsage.costMicros).mapWith(Number),
    })
    .from(s.aiUsage)
    .where(
      and(eq(s.aiUsage.job, "meeting"), gte(s.aiUsage.at, monthStart(now))),
    );
  return row;
}
