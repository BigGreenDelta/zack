import { and, eq, inArray, isNull } from "drizzle-orm";
import { comment, task } from "../db/schema.ts";
import { taskSuggestionState } from "../task-suggestion.ts";
import type { RunContext } from "./define.ts";
import { clearTaskInbox, stamp } from "./fields.ts";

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
