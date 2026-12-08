import { and, eq, or, type SQLWrapper, sql } from "drizzle-orm";
import { event, keyBundle, request, task } from "../db/schema.ts";
import { conflict, forbidden } from "../errors.ts";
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

export function requestTaskAvailable(taskId: SQLWrapper) {
  return sql`not exists (select 1 from ${task} where ${task.id} = ${taskId} and ${task.status} = 'trash')`;
}

export async function assertRequestTaskAvailable(
  ctx: OpContext,
  taskId: string | null,
) {
  if (!taskId) return;
  const [linked] = await ctx.db
    .select({ status: task.status })
    .from(task)
    .where(eq(task.id, taskId));
  if (linked?.status === "trash")
    conflict("This request’s task is in the trash.");
}

export function visibleRequestEvent(ctx: OpContext) {
  const snapshot = sql`coalesce(${event.after}, ${event.before})`;
  const viewer = ctx.actor.id;
  const reviewAudience = sql`(${event.entity} <> 'request' or coalesce(${snapshot}->'approval'->>'resource','') <> 'key-review' or ${viewer} in (${snapshot}->>'ownerId',${snapshot}->>'requesterId'))`;
  const leaseAudience = sql`(${event.entity} <> 'key_lease' or ${viewer} in (${snapshot}->>'personId',${snapshot}->>'requesterId') or
    ((${snapshot}->>'vouched')::boolean and exists(select 1 from ${keyBundle} where ${keyBundle.id}::text = ${snapshot}->>'bundleId' and ${keyBundle.ownerId}=${viewer})))`;
  return and(
    reviewAudience,
    leaseAudience,
    or(
      sql`${event.entity} not in ('request', 'request_secret')`,
      requestTaskVisibility(
        ctx,
        sql`case when ${event.entity} = 'request_secret' then (
      select ${request.taskId} from ${request}
      where ${request.id}::text = ${snapshot}->>'requestId'
    ) else (${snapshot}->>'taskId')::uuid end`,
      ),
    ),
  );
}
