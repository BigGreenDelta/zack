import { and, eq, isNull, type SQLWrapper, sql } from "drizzle-orm";
import * as s from "./db/schema.ts";
import type { OpContext } from "./ops/define.ts";
import { workRequestFor } from "./ops/handoff-work.ts";
import {
  requestParticipant,
  requestTaskVisibility,
} from "./ops/request-access.ts";

/**
 * A run's pointers into requests and signals. They stay on the server:
 * run operations and history leave them out, and run.continue hands out
 * only the answer it checked (resumeReadable).
 */
export const internalRunFields = [
  "resumeAnswer",
  "waitingRequestId",
  "resumeSignalCursor",
  "listenAfter",
  "connectionId",
] as const;

type Internal = (typeof internalRunFields)[number];
export type PublicRun<T> =
  T extends Partial<Record<Internal, unknown>> ? Omit<T, Internal> : T;

const harnessOutputFields = [
  "finalMessage",
  "outputTail",
  "summary",
  "evidence",
  "branch",
  "url",
  "externalRef",
  "providerRunId",
] as const;

export function publicRun<T>(row: T, outputReadable = true): PublicRun<T> {
  if (!row || typeof row !== "object") return row as PublicRun<T>;
  const rest = { ...row } as Record<string, unknown>;
  for (const field of internalRunFields) delete rest[field];
  if (!outputReadable) {
    for (const field of harnessOutputFields)
      if (field in rest) rest[field] = null;
    if ("hasOutput" in rest) rest.hasOutput = false;
  }
  return rest as PublicRun<T>;
}

type RunReader = Pick<OpContext, "actor" | "now" | "connectionId">;

export function runOutputReadable(
  ctx: RunReader,
  taskId: SQLWrapper = s.agentRun.taskId,
  agentId: SQLWrapper = s.agentRun.agentId,
  scopeEventId: SQLWrapper = s.agentRun.scopeEventId,
) {
  // workTaskId survives completion. The assignment event also records the
  // link, so detaching or deleting the request cannot expose an older run.
  return sql<boolean>`coalesce((${agentId})::text = ${ctx.actor.id}, false)
    or not exists (
      select 1
      from (
        select ${s.request.id} as id from ${s.request} where ${workRequestFor(taskId)}
        union
        select (change->>'id')::uuid
        from ${s.event} as assignment
        cross join lateral jsonb_array_elements(assignment.changes) as change
        where assignment.id = (${scopeEventId})::uuid
          and change->>'entity' = 'request'
          and change->'after'->'handoff'->>'workTaskId' = (${taskId})::text
      ) as work
      left join ${s.request} on ${s.request.id} = work.id
      where ${s.request.id} is null
        or not (${requestParticipant(ctx)} and ${requestTaskVisibility(ctx, s.request.taskId)})
    )`;
}

export async function runForReader<
  T extends Pick<typeof s.agentRun.$inferSelect, "id" | "agentId">,
>(ctx: OpContext, run: T): Promise<PublicRun<T>> {
  if (run.agentId === ctx.actor.id) return publicRun(run);
  const [access] = await ctx.db
    // Keep column qualifications in the subqueries of this single-table select.
    .select({ outputReadable: sql<boolean>`${runOutputReadable(ctx)}` })
    .from(s.agentRun)
    .where(eq(s.agentRun.id, run.id));
  return publicRun(run, access?.outputReadable ?? false);
}

/**
 * The running run a filing (request, key request) belongs to: this agent's
 * run on the task, started from the caller's session. agent_run.connectionId
 * is the connection that called run.start; the runner and the harness it
 * launches share their installation's credential. Without a connection on
 * either side (a server-side run, a zk_ token) both are null and match.
 * Another installation's filing on the same task belongs to no run.
 */
export function sessionRun(
  ctx: Pick<OpContext, "db" | "actor" | "connectionId">,
  taskId: string,
) {
  return ctx.db.query.agentRun.findFirst({
    where: and(
      eq(s.agentRun.taskId, taskId),
      eq(s.agentRun.agentId, ctx.actor.id),
      eq(s.agentRun.state, "running"),
      ctx.connectionId
        ? eq(s.agentRun.connectionId, ctx.connectionId)
        : isNull(s.agentRun.connectionId),
    ),
  });
}
