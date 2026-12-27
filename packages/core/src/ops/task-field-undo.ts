import { and, eq, inArray, notInArray, sql } from "drizzle-orm";
import { refuseHiddenValues } from "../acl/fields.ts";
import * as s from "../db/schema.ts";
import { taskField, taskFieldValue } from "../db/schema-ours.ts";
import { conflict } from "../errors.ts";
import { taskNames } from "../task-keys.ts";
import type { RunContext } from "./define.ts";

/**
 * After an undo: every stored value of the choice fields it touched has to be
 * one of the field's choices. Runs once all changes are back, because undoing
 * a rename passes through a state where field and tasks do not match.
 */
export async function checkChoicesAfterUndo(
  ctx: RunContext,
  changes: s.Change[],
) {
  const ids = changes.flatMap(({ entity, id, before, after }) =>
    entity === "task_field"
      ? [id]
      : entity === "task_field_value"
        ? [String((before ?? after)?.fieldId)]
        : [],
  );
  if (!ids.length) return;
  const fields = await ctx.db
    .select()
    .from(taskField)
    .where(and(inArray(taskField.id, ids), eq(taskField.kind, "choice")));
  for (const { id, name, choices } of fields) {
    await refuseHiddenValues(
      ctx.db,
      choices?.length
        ? sql`v.field_id = ${id} and v.value not in ${choices}`
        : sql`v.field_id = ${id}`,
    );
    const lost = await ctx.db
      .select({ num: s.task.num, value: taskFieldValue.value })
      .from(taskFieldValue)
      .innerJoin(s.task, eq(s.task.id, taskFieldValue.taskId))
      .where(
        and(
          eq(taskFieldValue.fieldId, id),
          notInArray(taskFieldValue.value, choices ?? []),
        ),
      )
      .orderBy(s.task.num);
    if (!lost.length) continue;
    const values = [...new Set(lost.map(({ value }) => value))].join(", ");
    const tasks = await taskNames(ctx.db, lost.slice(0, 5));
    conflict(
      `After this undo, tasks would hold a value that is not a choice of ${name} (${values}): ${tasks.join(", ")}${lost.length > 5 ? " and more" : ""}.`,
      "Add the choice again with field.update, or set another value on these tasks. Then undo again.",
    );
  }
}
