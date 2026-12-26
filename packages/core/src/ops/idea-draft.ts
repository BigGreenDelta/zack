import { eq } from "drizzle-orm";
import { mayEdit } from "../acl/recipients.ts";
import { textDraft } from "../db/schema-ours.ts";
import { conflict, maxLengthMessage, validation } from "../errors.ts";
import { mergeMarkdown } from "../merge-markdown.ts";
import { fieldLimits } from "../text-limits.ts";
import type { RunContext } from "./define.ts";
import { mayReadDrafts } from "./draft-read.ts";
import { cardChanged } from "./draft-reminders.ts";

/** Called under the decision, promotion or archive write lock. A failed
 * transition rolls the publication and the draft removal back together. */
async function finishNotes(
  ctx: RunContext,
  kind: "idea" | "asset",
  id: string,
  published: string,
  message: string,
) {
  if (ctx.actor.kind !== "human" || !mayReadDrafts(ctx)) return;
  const [draft] = await ctx.db
    .select()
    .from(textDraft)
    .where(eq(kind === "idea" ? textDraft.ideaId : textDraft.assetId, id));
  if (!draft || !(await mayEdit(ctx.db, ctx.actor.id, kind, id))) return;
  const text = mergeMarkdown(draft.base, draft.text, published);
  if (text === null) conflict(message);
  if (kind === "asset" && text.length > fieldLimits.assetNotes)
    validation(maxLengthMessage(fieldLimits.assetNotes, text.length));
  await ctx.db.delete(textDraft).where(eq(textDraft.id, draft.id));
  if (draft.remindedAt) cardChanged(ctx, draft.changedBy);
  return text;
}

export async function finishIdeaNotes(
  ctx: RunContext,
  idea: { id: string; num: number; notesMd: string | null },
) {
  const text = await finishNotes(
    ctx,
    "idea",
    idea.id,
    idea.notesMd ?? "",
    `Resolve the notes conflict in I-${idea.num} first.`,
  );
  if (text !== undefined) return { notesMd: text || null };
}

export async function finishAssetNotes(
  ctx: RunContext,
  asset: { id: string; notes: string },
) {
  const notes = await finishNotes(
    ctx,
    "asset",
    asset.id,
    asset.notes,
    "Resolve the asset notes conflict before archiving.",
  );
  if (notes !== undefined)
    return { notes, textBy: ctx.actor.id, agentWritten: false };
}
