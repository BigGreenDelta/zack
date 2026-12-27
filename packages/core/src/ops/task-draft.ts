import { eq } from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import { mayEdit } from "../acl/recipients.ts";
import { textDraft } from "../db/schema-ours.ts";
import { conflict } from "../errors.ts";
import { mergeMarkdown } from "../merge-markdown.ts";
import { taskName } from "../task-keys.ts";
import type { RunContext } from "./define.ts";
import { mayReadDrafts } from "./draft-read.ts";
import { cardChanged, remindDrafts } from "./draft-reminders.ts";
import { checkText } from "./fields.ts";

/** Fold publication into the status write under the same transaction lock.
 * A caller that cannot see the draft must never publish it implicitly. */
export async function finishDescription(
  ctx: RunContext,
  task: { id: string; num: number; body: string | null },
) {
  const { db, actor } = ctx;
  if (actor.kind !== "human" || !mayReadDrafts(ctx)) {
    await asServer(db, () => remindDrafts(ctx, false, task.id));
    return;
  }
  const [draft] = await db
    .select()
    .from(textDraft)
    .where(eq(textDraft.taskId, task.id));
  if (!draft || !(await mayEdit(db, actor.id, "task", task.id))) return;
  const body = mergeMarkdown(draft.base, draft.text, task.body ?? "");
  if (body === null)
    conflict(
      `Unpublished text conflicts with the published description of ${await taskName(ctx.db, task)}. Resolve the conflict in the task first.`,
    );
  checkText(ctx, "body", body);
  await db.delete(textDraft).where(eq(textDraft.id, draft.id));
  if (draft.remindedAt) cardChanged(ctx, draft.changedBy);
  return body.trim() ? body : null;
}
