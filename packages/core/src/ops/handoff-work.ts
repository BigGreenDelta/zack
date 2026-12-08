import { and, eq, gt, isNull, type SQLWrapper, sql } from "drizzle-orm";
import * as s from "../db/schema.ts";
import type { OpContext, RunContext } from "./define.ts";

type Request = typeof s.request.$inferSelect;
export const workerTtl = 40_000;

export function readyWorker(ctx: Pick<OpContext, "now">, agentId: SQLWrapper) {
  return sql`exists(select 1 from ${s.worker} w where w.agent_id = ${agentId} and w.state = 'ready' and cardinality(w.harnesses)>0 and w.last_seen > ${new Date(+ctx.now - workerTtl).toISOString()})`;
}

export async function deliverWorkTask(ctx: RunContext, row: Request) {
  if (
    !row.handoff ||
    !row.targetId ||
    !row.decision ||
    row.decision === "denied" ||
    row.handoff.workTaskId
  )
    return row;
  const [recipient] = await ctx.db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(
      and(
        eq(s.actor.id, row.targetId),
        isNull(s.actor.disabledAt),
        readyWorker(ctx, s.actor.id),
      ),
    );
  if (!recipient) return row;
  const origin = row.taskId
    ? await ctx.db.query.task.findFirst({ where: eq(s.task.id, row.taskId) })
    : null;
  if (origin?.status === "trash") return row;
  const child = await ctx.audit.insert("task", {
    creatorId: row.requesterId,
    assigneeId: row.targetId,
    status: "todo",
    weight: "easy",
    title: Array.from(row.question.question).slice(0, 120).join(""),
    projectId: origin?.projectId,
    body: [
      row.question.activity,
      row.handoff.evidenceNeeded,
      `Anfrage ${row.id}`,
    ].join("\n"),
  });
  return ctx.audit.update("request", row, {
    handoff: {
      ...row.handoff,
      workTaskId: child.id,
      workTaskNumber: child.num,
    },
  });
}

export const workRequestFor = (id: string | SQLWrapper) =>
  sql`${s.request.handoff}->>'workTaskId' = (${id})::text`;

/** Only the server-created assignment can use the requesting agent's frozen
 * instructions. Recheck both identities, consent, tag, project and deadline. */
export function selfHandoff(now: Date) {
  return sql`exists(
    select 1 from ${s.request} r
    join ${s.actor} sender on sender.id=r.requester_id and sender.kind='agent' and sender.disabled_at is null
    join ${s.actor} recipient on recipient.id=r.target_id and recipient.kind='agent' and recipient.disabled_at is null
    join ${s.actor} owner on owner.id=recipient.owner_id and owner.id=sender.owner_id and owner.id=r.owner_id
    left join ${s.task} origin on origin.id=r.task_id
    where r.handoff->>'workTaskId'=${s.task.id}::text and r.target_id=${s.task.assigneeId}
      and r.requester_id=${s.task.creatorId} and owner.disabled_at is null and owner.kind='human'
      and coalesce(owner.autonomy_preset,'safe') in ('safe','self') and r.decision in ('preset','standing','once')
      and (r.handoff->>'capability' is null or recipient.capability_profile->'tags' ? (r.handoff->>'capability'))
      and (r.decision <> 'standing' or recipient.capability_profile->'allowed' ? (r.handoff->>'capability'))
      and r.answered_at is null and r.stopped_at is null and r.closed_at is null and r.fallback_at is null and r.deadline > ${now.toISOString()}
      and origin.status is distinct from 'trash' and origin.project_id is not distinct from ${s.task.projectId}
  )`;
}

export async function pendingWorkRequest(ctx: RunContext, taskId: string) {
  return ctx.db.query.request.findFirst({
    where: and(
      workRequestFor(taskId),
      eq(s.request.targetId, ctx.actor.id),
      gt(s.request.deadline, ctx.now.toISOString()),
      isNull(s.request.answeredAt),
      isNull(s.request.closedAt),
      isNull(s.request.stoppedAt),
    ),
  });
}
