import { or, sql, type SQLWrapper } from "drizzle-orm";
import { task } from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import type { OpContext } from "./define.ts";

/** Central seam for private-task scope. Every request audience also needs task access. */
export function requestTaskVisibility(_ctx: Pick<OpContext, "actor">, taskId: SQLWrapper) {
  return sql`(${taskId} is null or exists (
    select 1 from ${task} where ${task.id} = ${taskId}
  ))`;
}

export async function assertRequestTaskVisible(ctx: OpContext, taskId: string | null) {
  if (!taskId) return;
  const [row] = await ctx.db.select({ id: task.id }).from(task).where(
    sql`${task.id} = ${taskId} and ${requestTaskVisibility(ctx, sql`${taskId}::uuid`)}`,
  ).limit(1);
  if (!row) forbidden("This request’s task is not available.");
}

export function visibleRequestEvent(ctx: OpContext) {
  // UUID comes only from the audited task foreign key.
  return or(
    sql`event.entity not in ('request', 'request_secret')`,
    requestTaskVisibility(ctx, sql`nullif(coalesce(event.after->>'taskId', event.before->>'taskId'), '')::uuid`),
  );
}
