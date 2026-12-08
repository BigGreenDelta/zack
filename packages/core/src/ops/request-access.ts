import { or, type SQLWrapper, sql } from "drizzle-orm";
import { event, request, task } from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import type { OpContext } from "./define.ts";

/** Central seam for private-task scope. Every request audience also needs task access. */
export function requestTaskVisibility(
  _ctx: Pick<OpContext, "actor">,
  taskId: SQLWrapper,
) {
  return sql`(${taskId} is null or exists (
    select 1 from ${task} where ${task.id} = ${taskId}
  ))`;
}

export async function canSeeRequestTask(ctx: OpContext, taskId: string | null) {
  if (!taskId) return true;
  const [row] = await ctx.db
    .select({ id: task.id })
    .from(task)
    .where(
      sql`${task.id} = ${taskId} and ${requestTaskVisibility(ctx, sql`${taskId}::uuid`)}`,
    )
    .limit(1);
  return !!row;
}

export async function assertRequestTaskVisible(
  ctx: OpContext,
  taskId: string | null,
) {
  if (!(await canSeeRequestTask(ctx, taskId)))
    forbidden("This request’s task is not available.");
}

export function visibleRequestEvent(ctx: OpContext) {
  const snapshot = sql`coalesce(${event.after}, ${event.before})`;
  return or(
    sql`${event.entity} not in ('request', 'request_secret')`,
    requestTaskVisibility(
      ctx,
      sql`case when ${event.entity} = 'request_secret' then (
      select ${request.taskId} from ${request}
      where ${request.id}::text = ${snapshot}->>'requestId'
    ) else (${snapshot}->>'taskId')::uuid end`,
    ),
  );
}
