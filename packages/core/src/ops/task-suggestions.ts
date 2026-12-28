import { isDeepStrictEqual } from "node:util";
import { and, eq, inArray, isNull } from "drizzle-orm";
import { comment, task } from "../db/schema.ts";
import { taskSuggestionState } from "../task-suggestion.ts";
import type { RunContext } from "./define.ts";
import {
  addComment,
  clearTaskInbox,
  notify,
  reviewers,
  stamp,
} from "./fields.ts";

/** Use the final task values and include the closures in the edit's undo. */
export async function settleTaskSuggestions(ctx: RunContext) {
  const ids = [...ctx.audit.touched.taskEdits];
  if (!ids.length) return;
  const rows = await ctx.db
    .select({ current: task, suggestion: comment })
    .from(comment)
    .innerJoin(task, eq(task.id, comment.taskId))
    .where(
      and(
        inArray(comment.taskId, ids),
        eq(comment.kind, "suggestion"),
        isNull(comment.resolvedAt),
      ),
    );
  for (const { current, suggestion } of rows) {
    if (
      !suggestion.patch ||
      !taskSuggestionState(current, suggestion.patch).matches
    )
      continue;
    await ctx.audit.update("comment", suggestion, {
      resolvedAt: stamp(ctx),
      resolvedBy: ctx.actor.id,
    });
    await clearTaskInbox(ctx, current, "suggestion", "applied", {
      commentId: suggestion.id,
    });
  }
}

export async function suggestTaskEdit(
  ctx: RunContext,
  current: typeof task.$inferSelect,
  patch: NonNullable<typeof comment.$inferSelect.patch>,
) {
  // Serialize concurrent retries before looking for the first open proposal.
  await ctx.db
    .select({ id: task.id })
    .from(task)
    .where(eq(task.id, current.id))
    .for("update");
  const { base, ...values } = patch;
  const open = await ctx.db
    .select()
    .from(comment)
    .where(
      and(
        eq(comment.taskId, current.id),
        eq(comment.authorId, ctx.actor.id),
        eq(comment.kind, "suggestion"),
        isNull(comment.resolvedAt),
      ),
    );
  const existing = open.find((row) => {
    const state = taskSuggestionState(current, row.patch);
    return !state.conflict && isDeepStrictEqual(state.pending, values);
  });
  if (existing) return existing;
  const suggestion = await addComment(ctx, current, {
    body: "Suggested task edit.",
    kind: "suggestion",
    patch,
  });
  await notify(
    ctx,
    current,
    "suggestion",
    await reviewers(ctx, current),
    suggestion.id,
  );
  return suggestion;
}
