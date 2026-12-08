import { eq, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import type { AiTier } from "./jobs.ts";
import { noticeOwners, systemAudit } from "./notice.ts";
import { priceOf } from "./prices.ts";
import type { AiProvider, ModelInfo } from "./provider.ts";

/**
 * Each tier follows one model line of the Models API (`line`, which the API
 * says not to infer from the id). Lines outside this map (Fable, Mythos, any
 * new one) are never picked by "newest", whatever their release date.
 */
export const tierLines = {
  fast: "haiku",
  balanced: "sonnet",
  deep: "opus",
} as const satisfies Record<AiTier, string>;

/** Known-good ids used when the Models API cannot be read. */
export const pinnedModels: Record<AiTier, string> = {
  fast: "claude-haiku-5-5",
  balanced: "claude-sonnet-5-5",
  deep: "claude-opus-5-5",
};

export const tierLabels: Record<AiTier, string> = {
  fast: "schnelle Jobs",
  balanced: "mittlere Jobs",
  deep: "schwere Jobs",
};

/** How long a resolved model is trusted before the Models API is asked again. */
export const resolveEvery = 24 * 60 * 60_000;
/** After a failed lookup, the next attempt waits this long. */
const retryAfterFailure = 15 * 60_000;
/** A model scheduled to retire within this window is no longer chosen. */
const retireMargin = 30 * 24 * 60 * 60_000;

/**
 * Whether a model can replace the tier's current one without code changes:
 * same line, active, not about to retire, and accepting the request every job
 * sends (adaptive thinking, effort "low", structured output).
 */
export function dropIn(
  model: ModelInfo,
  tier: AiTier,
  now: Date,
  rejected: readonly string[] = [],
) {
  const caps = model.capabilities;
  return (
    model.line === tierLines[tier] &&
    (model.lifecycle ?? "active") === "active" &&
    !model.deprecated_at &&
    (!model.retires_at ||
      Date.parse(model.retires_at) > now.getTime() + retireMargin) &&
    !rejected.includes(model.id) &&
    !!caps?.structured_outputs?.supported &&
    !!caps.effort?.low?.supported &&
    !!caps.thinking?.types?.adaptive?.supported
  );
}

/** Newest drop-in model of the tier's line by release date, if any. */
export function newestModel(
  models: ModelInfo[],
  tier: AiTier,
  now: Date,
  rejected: readonly string[] = [],
) {
  return models
    .filter((model) => dropIn(model, tier, now, rejected))
    .sort(
      (a, b) =>
        Date.parse(b.created_at) - Date.parse(a.created_at) ||
        b.id.localeCompare(a.id),
    )[0];
}

export async function workspaceSettings(db: Db) {
  const where = eq(s.workspaceSetting.id, s.workspaceSettingId);
  const [row] = await db.select().from(s.workspaceSetting).where(where);
  if (row) return row;
  await db.insert(s.workspaceSetting).values({}).onConflictDoNothing();
  const [created] = await db.select().from(s.workspaceSetting).where(where);
  return created;
}

export type Resolved = {
  tier: AiTier;
  model: string;
  origin: "api" | "pinned" | "override";
  resolvedAt: string | null;
  checkedAt: string | null;
};

const names = new Map<string, string>();
const capabilities = new Map<string, ModelInfo["capabilities"]>();

/**
 * Whether a model accepts a thinking type, from the last Models API answer;
 * before one, only the pinned Sonnet is known to accept "between_tools".
 */
export function acceptsThinking(model: string, type: "between_tools") {
  const caps = capabilities.get(model);
  if (caps) return !!caps.thinking?.types?.[type]?.supported;
  return model === pinnedModels.balanced;
}
/** The API's display name; before the first answer, "Claude Haiku 5.5" from the id. */
const displayName = (id: string) => {
  const known = names.get(id);
  if (known) return known;
  const match = /^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?$/u.exec(id);
  if (!match) return id;
  const [, line, major, minor] = match;
  return `Claude ${line[0].toUpperCase()}${line.slice(1)} ${major}${minor ? `.${minor}` : ""}`;
};

/**
 * The model a tier uses now. The owner's override wins; otherwise the stored
 * choice is used for a day, then the Models API is asked again. When the
 * newest drop-in model of the line changes, the change is audited and the
 * owners get one sentence in their Inbox.
 */
export async function resolveTier(
  db: Db,
  provider: AiProvider | undefined,
  tier: AiTier,
  now: Date,
  { force = false }: { force?: boolean } = {},
): Promise<Resolved> {
  const settings = await workspaceSettings(db);
  const override = settings.aiTierModels[tier];
  const [row] = await db.select().from(s.aiTier).where(eq(s.aiTier.tier, tier));
  if (override)
    return {
      tier,
      model: override,
      origin: "override",
      resolvedAt: row?.resolvedAt ?? null,
      checkedAt: row?.checkedAt ?? null,
    };
  if (row && !force && now.getTime() - Date.parse(row.checkedAt) < resolveEvery)
    return { ...row };

  return db.transaction(async (tx) => {
    // One lookup per tier at a time; a second caller reuses its answer.
    await tx.execute(
      sql`select pg_advisory_xact_lock(60217011, ${tiers.indexOf(tier)})`,
    );
    const [current] = await tx
      .select()
      .from(s.aiTier)
      .where(eq(s.aiTier.tier, tier));
    if (
      current &&
      !force &&
      now.getTime() - Date.parse(current.checkedAt) < resolveEvery
    )
      return { ...current };
    let models: ModelInfo[] | undefined;
    try {
      models = provider ? await provider.listModels() : undefined;
    } catch {
      models = undefined;
    }
    for (const model of models ?? []) {
      names.set(model.id, model.display_name);
      capabilities.set(model.id, model.capabilities);
    }
    const at = now.toISOString();
    if (!models) {
      // Keep the last good answer; without one, the pinned id. Ask again soon.
      const retryAt = new Date(
        now.getTime() - resolveEvery + retryAfterFailure,
      ).toISOString();
      if (current) {
        await tx
          .update(s.aiTier)
          .set({ checkedAt: retryAt })
          .where(eq(s.aiTier.id, current.id));
        return { ...current, checkedAt: retryAt };
      }
      const [created] = await tx
        .insert(s.aiTier)
        .values({
          tier,
          model: pinnedModels[tier],
          origin: "pinned",
          resolvedAt: at,
          checkedAt: retryAt,
        })
        .returning();
      return { ...created };
    }
    const newest = newestModel(models, tier, now, current?.rejected);
    const model = newest?.id ?? pinnedModels[tier];
    const origin = newest ? "api" : "pinned";
    const audit = systemAudit(tx, now, "ai.resolve");
    if (!current) {
      const created = await audit.insert("ai_tier", {
        tier,
        model,
        origin,
        resolvedAt: at,
        checkedAt: at,
      });
      await audit.flush(
        `KI-Modell für ${tierLabels[tier]}: ${displayName(model)}.`,
      );
      return { ...created };
    }
    if (current.model === model) {
      await tx
        .update(s.aiTier)
        .set({ checkedAt: at, origin })
        .where(eq(s.aiTier.id, current.id));
      return { ...current, origin, checkedAt: at };
    }
    const updated = await audit.update("ai_tier", current, {
      model,
      origin,
      resolvedAt: at,
      checkedAt: at,
    });
    const unknown = priceOf(model).known
      ? ""
      : " Der Preis ist noch nicht hinterlegt; Zack rechnet ihn vorsichtig wie das teuerste Modell.";
    const sentence = `Zack nutzt jetzt ${displayName(model)} für ${tierLabels[tier]} (bisher ${displayName(current.model)}).${unknown}`;
    await audit.flush(sentence);
    await noticeOwners(tx, sentence, now);
    return { ...updated };
  });
}

const tiers = Object.keys(tierLines) as AiTier[];
export const allTiers = tiers;

/**
 * A model the API refused as not drop-in (a required parameter changed): the
 * tier never picks it again and falls back until the next newer model.
 */
export async function rejectModel(db: Db, tier: AiTier, model: string) {
  await db
    .update(s.aiTier)
    .set({
      rejected: sql`array_append(${s.aiTier.rejected}, ${model})`,
      // Resolve again on the next call.
      checkedAt: new Date(0).toISOString(),
    })
    .where(eq(s.aiTier.tier, tier));
}

export { displayName };
