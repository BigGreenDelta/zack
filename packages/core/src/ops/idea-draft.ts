import { eq } from "drizzle-orm";
import { mayEdit } from "../acl/recipients.ts";
import { textDraft } from "../db/schema-ours.ts";
import { conflict } from "../errors.ts";
import { mergeMarkdown } from "../merge-markdown.ts";
import type { RunContext } from "./define.ts";
import { mayReadDrafts } from "./draft-read.ts";
import { cardChanged } from "./draft-reminders.ts";

/** Called under the decision or promotion write lock. A failed transition
 * rolls the publication and the draft removal back together. */
export async function finishIdeaNotes(
  ctx: RunContext,
  idea: { id: string; num: number; notesMd: string | null },
) {
  if (ctx.actor.kind !== "human" || !mayReadDrafts(ctx)) return;
  const [draft] = await ctx.db
    .select()
    .from(textDraft)
    .where(eq(textDraft.ideaId, idea.id));
  if (!draft || !(await mayEdit(ctx.db, ctx.actor.id, "idea", idea.id))) return;
  const text = mergeMarkdown(draft.base, draft.text, idea.notesMd ?? "");
  if (text === null)
    conflict(`Resolve the notes conflict in I-${idea.num} first.`);
  await ctx.db.delete(textDraft).where(eq(textDraft.id, draft.id));
  if (draft.remindedAt) cardChanged(ctx, draft.changedBy);
  return { notesMd: text || null };
}
