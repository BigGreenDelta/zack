import { eq, type SQLWrapper, sql } from "drizzle-orm";
import { event, keyBundle, request, task } from "../db/schema.ts";
import { conflict, forbidden } from "../errors.ts";
import type { OpContext } from "./define.ts";

import { authorizedRelease } from "./handoff-consent.ts";

export const keyBatchRef = sql<string>`${request.approval}->'review'->>'batch'`;

export function keyReviewBatch(approval: unknown) {
  const card = approval as typeof request.$inferSelect.approval;
  return card?.resource === "key-review" ? card.review?.batch : undefined;
}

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

export const releasedRequestDecisions = ["once", "standing", "preset"] as const;

type RequestAudience = Record<
  "requesterId" | "ownerId" | "reviewerId" | "targetId" | "decision",
  SQLWrapper
>;

export function requestParticipant(
  ctx: OpContext,
  audience: RequestAudience = request,
) {
  const id = ctx.actor.id;
  return sql<boolean>`coalesce((
    ${audience.requesterId} = ${id}
    or ${audience.ownerId} = ${id}
    or ${audience.reviewerId} = ${id}
    or (${audience.targetId} = ${id} and ${audience.decision} in
      (${sql.join(
        releasedRequestDecisions.map((value) => sql`${value}`),
        sql`, `,
      )}) and ${audience === request ? sql`(${request.answeredAt} is not null or ${authorizedRelease(ctx.now, request.id)})` : sql`true`})
  ), false)`;
}

function snapshotParticipant(ctx: OpContext, snapshot: SQLWrapper) {
  const field = (key: keyof RequestAudience) => sql`(${snapshot}->>${key})`;
  return requestParticipant(ctx, {
    requesterId: field("requesterId"),
    ownerId: field("ownerId"),
    reviewerId: field("reviewerId"),
    targetId: field("targetId"),
    decision: field("decision"),
  });
}

/** Keep all request changes in an event within the request's audience. */
export function visibleRequestEvent(
  ctx: OpContext,
  changes: SQLWrapper = event.changes,
) {
  // A personal bundle is its person's (key-bundles.ts visibleBundle): its
  // changes, and its stored versions, are nobody else's history.
  const person =
    (ctx.actor.kind === "human" ? ctx.actor.id : ctx.actor.ownerId) ?? "";
  const othersPersonal = (name: SQLWrapper, owner: SQLWrapper) =>
    sql`((${name}) = ('personal-' || (${owner})) and (${owner}) <> ${person})`;
  return sql<boolean>`not exists (
      select 1
      from jsonb_array_elements(${changes}) as change
      cross join lateral (
        select coalesce(nullif(change->'after', 'null'), change->'before') as row
      ) as snapshot
      left join ${request} on ${request.id} = (
        case when change->>'entity' = 'request' then change->>'id'
          else coalesce(change->'after'->>'requestId', change->'before'->>'requestId') end
      )::uuid
      where case change->>'entity'
        when 'request' then not (
          -- An irreversible removal stores only the ID. It has no snapshot to protect.
          (change->>'after' is null and change->'before' = jsonb_build_object('id', change->>'id'))
          or (${snapshotParticipant(ctx, sql`row`)}
            and (${request.id} is null or ${requestParticipant(ctx)})
            and ${requestTaskVisibility(ctx, sql`coalesce(${request.taskId}, (row->>'taskId')::uuid)`)})
        )
        when 'key_lease' then not coalesce((
          ${ctx.actor.id} in (row->>'requesterId', row->>'personId') or
          ((row->>'vouched')::boolean and exists (
            select 1 from ${keyBundle} where ${keyBundle.id}::text = row->>'bundleId'
            and ${keyBundle.ownerId} = ${ctx.actor.id}
          ))
        ),false)
        when 'key_access' then not coalesce((
          row->>'actorId' = ${ctx.actor.id} or exists (
            select 1 from ${keyBundle} where ${keyBundle.id}::text = row->>'bundleId'
            and ${keyBundle.ownerId} = ${ctx.actor.id}
          )
        ),false)
        when 'key_bundle' then coalesce(${othersPersonal(sql`row->>'name'`, sql`row->>'ownerId'`)}, false)
        when 'key_version' then exists (
          select 1 from ${keyBundle} where ${keyBundle.id}::text = row->>'bundleId'
          and ${othersPersonal(keyBundle.name, sql`${keyBundle.ownerId}::text`)}
        )
        when 'request_secret' then row->>'requestId' is not null and not (
          ${requestParticipant(ctx)} and ${requestTaskVisibility(ctx, request.taskId)}
        )
        when 'inbox_item' then (coalesce(change->'after'->>'requestId', change->'before'->>'requestId') is not null and not (
          ${requestParticipant(ctx)} and ${requestTaskVisibility(ctx, request.taskId)}
        )) or (row->>'kind' = 'key_ended' and row->>'actorId' <> ${person})
        else false
      end
    )`;
}
