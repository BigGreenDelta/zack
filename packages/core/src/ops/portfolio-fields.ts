import { and, eq, isNull, sql } from "drizzle-orm";
import { z } from "zod";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { conflict, found, validation } from "../errors.ts";
import type { OpContext, RunContext } from "./define.ts";
import { recordId, slug, stamp } from "./fields.ts";

export const line = (max: number, description: string) =>
  z
    .string()
    .trim()
    .min(1)
    .max(max)
    .regex(/^[^\r\n]+$/)
    .describe(description);
export const portfolioRef = z
  .string()
  .max(88)
  .regex(/^(?:asset|project|idea):[^:]+$/)
  .refine((ref) => {
    const [kind, id] = ref.split(":");
    return kind === "project"
      ? slug.safeParse(id).success
      : id !== undefined &&
          id === id.toLowerCase() &&
          recordId.safeParse(id).success;
  }, "Use a lowercase UUID or project slug in the reference.")
  .describe("Reference asset:<UUID>, project:<slug> or idea:<UUID>.");
export const agentWritten = (ctx: OpContext) =>
  ctx.actor.kind === "agent" || !!ctx.proposed;
export const authorship = (ctx: RunContext) => ({
  createdBy: ctx.actor.id,
  textBy: ctx.actor.id,
  agentWritten: agentWritten(ctx),
});

export async function getAsset(ctx: OpContext, id: string, archived = false) {
  const [row] = await ctx.db.select().from(s.asset).where(eq(s.asset.id, id));
  const result = found(row, "Asset");
  if (result.archivedAt && !archived) conflict("This asset is archived.");
  return result;
}

export async function ideaNodes(db: Db) {
  // Ideas are an optional module. Test for its schema before referencing the table.
  const available = await db
    .select({ count: sql<number>`count(*)::int` })
    .from(sql`information_schema.columns`)
    .where(
      sql`table_schema = 'public' and table_name = 'idea' and column_name in ('id', 'title')`,
    );
  if (available[0].count !== 2) return [];
  const rows = await db
    .select({
      id: sql<string>`entry.id::text`,
      title: sql<string>`entry.title`,
      status: sql<
        string | null
      >`coalesce(to_jsonb(entry)->>'status', to_jsonb(entry)->>'state')`,
    })
    .from(sql`public.idea as entry`)
    .where(
      sql`to_jsonb(entry)->>'archived_at' is null and to_jsonb(entry)->>'removed_at' is null`,
    )
    .orderBy(sql`entry.title, entry.id`);
  return rows.map(({ id, ...row }) => ({
    id: `idea:${id}`,
    kind: "idea" as const,
    ...row,
  }));
}

export async function validateRef(
  ctx: OpContext,
  ref: string,
  archived = false,
) {
  const [kind, id] = ref.split(":");
  if (kind === "project") {
    const [row] = await ctx.db
      .select({ id: s.project.id })
      .from(s.project)
      .where(
        and(
          eq(s.project.slug, slug.parse(id)),
          archived ? undefined : isNull(s.project.archivedAt),
        ),
      );
    found(row, "Project");
  } else if (kind === "asset") {
    await getAsset(ctx, recordId.parse(id), archived);
  } else {
    recordId.parse(id);
    if (!(await ideaNodes(ctx.db)).some((row) => row.id === ref))
      validation("This idea is unavailable.");
  }
}

export function requireProtectedRemoval(
  ctx: RunContext,
  entry: { textBy: string },
) {
  if (ctx.actor.kind === "agent" && entry.textBy !== ctx.actor.id)
    conflict("Ask a person to remove this entry.");
}

export async function proposePortfolio(
  ctx: RunContext,
  args: Pick<
    typeof s.portfolioSuggestion.$inferInsert,
    "op" | "input" | "base" | "title" | "preview" | "sourceId" | "evidence"
  >,
  recipientId = ctx.actor.ownerId ?? ctx.actor.id,
  authorId = ctx.actor.id,
) {
  const proposal = await ctx.audit.insert("portfolio_suggestion", {
    ...args,
    authorId,
    recipientId,
  });
  await ctx.audit.insert("inbox_item", {
    actorId: recipientId,
    kind: "suggestion",
    portfolioSuggestionId: proposal.id,
  });
  return { suggestionId: proposal.id };
}

export function changedText(
  row: s.Snapshot,
  input: s.Snapshot,
  fields: string[],
) {
  return fields.filter(
    (key) =>
      Object.hasOwn(input, key) &&
      input[key] !== undefined &&
      JSON.stringify(input[key]) !== JSON.stringify(row[key]),
  );
}

const changeLabels: Record<string, string> = {
  title: "Titel",
  summary: "Kurzbeschreibung",
  notes: "Notizen",
  tags: "Tags",
  status: "Zustand",
  project: "Projekt",
  relationship: "Beziehung",
  useFor: "Wofür",
  lastContact: "Zuletzt gesprochen",
  expectedEffect: "Erwarteter Effekt",
  value: "Wert",
  effort: "Aufwand",
  confidence: "Sicherheit",
  sentence: "Erfolg",
  kind: "Art",
  at: "Datum",
  contactId: "Kontakt",
  of: "Zuordnung",
  pinned: "Angeheftet",
  body: "Beschreibung",
  assignee: "Zuständig",
  weight: "Gewicht",
  time: "Uhrzeit",
  weekdays: "Wochentage",
  everyWeeks: "Abstand in Wochen",
  assetId: "Hebel",
};

export function portfolioChangePreview(input: s.Snapshot) {
  return Object.entries(input)
    .filter(([key, value]) => key !== "id" && value !== undefined)
    .map(([key, value]) => {
      const proposed =
        value === true
          ? "Ja"
          : value === false
            ? "Nein"
            : value === null ||
                value === "" ||
                (Array.isArray(value) && !value.length)
              ? "Leeren"
              : String(value);
      return `${changeLabels[key] ?? key}: ${proposed}`;
    })
    .join("\n\n");
}

export async function protectPortfolioText(
  ctx: RunContext,
  op: "asset.update" | "win.update" | "routine.update",
  row: s.Snapshot & { textBy: string },
  input: s.Snapshot,
  title: string,
  fields: string[],
  normalized = input,
) {
  const changed = changedText(row, normalized, Object.keys(normalized));
  if (
    ctx.actor.kind !== "agent" ||
    row.textBy === ctx.actor.id ||
    !changed.some((key) => fields.includes(key))
  )
    return;
  const patch = Object.fromEntries([
    ["id", input.id],
    ...changed.map((key) =>
      key === "projectId" ? ["project", input.project] : [key, input[key]],
    ),
  ]);
  return proposePortfolio(ctx, {
    op,
    input: patch,
    title,
    base: Object.fromEntries(
      [...changed, "textBy"].map((key) => [key, row[key]]),
    ),
    preview: portfolioChangePreview(patch),
  });
}

export async function closePortfolioSuggestion(
  ctx: RunContext,
  suggestion: typeof s.portfolioSuggestion.$inferSelect,
  apply: boolean,
) {
  const result = await ctx.audit.update("portfolio_suggestion", suggestion, {
    resolvedAt: stamp(ctx),
    resolvedBy: ctx.actor.id,
  });
  const [item] = await ctx.db
    .select()
    .from(s.inboxItem)
    .where(eq(s.inboxItem.portfolioSuggestionId, suggestion.id));
  if (item)
    await ctx.audit.update("inbox_item", item, {
      clearedAt: stamp(ctx),
      action: apply ? "applied" : "dismissed",
    });
  return result;
}
