import { sql } from "drizzle-orm";
import * as s from "../db/schema.ts";
import type { OpContext } from "./define.ts";

// Only questions from the current assignee can pause their work. A handoff,
// terminal prompt or action approval has its own lifecycle.
const linked = sql`r.task_id = ${s.task.id} and r.requester_id = ${s.task.assigneeId}
  and ${s.task.status} not in ('done','trash')
  and r.handoff is null and r.prompt is null and r.approval is null and r.action is null
  and r.stopped_at is null and r.closed_at is null`;

function pending(now: Date) {
  return sql`r.answered_at is null and r.fallback_at is null and r.deadline > ${now.toISOString()}`;
}

export function awaitingDecision(now: Date) {
  return sql<boolean>`exists (select 1 from request r where ${linked} and ${pending(now)})`;
}

export type TaskDecision = { stage: "waiting" | "answered"; people: string[] };

// Show the existence of the hold on the shared task. Only the participants
// see who was asked. The question and answer stay on the private request.
export function taskDecision(ctx: OpContext) {
  const waiting = pending(ctx.now);
  return sql<TaskDecision | null>`(
    select jsonb_build_object(
      'stage', case when bool_or(${waiting}) then 'waiting' else 'answered' end,
      'people', coalesce(jsonb_agg(distinct person.handle order by person.handle)
        filter (where ${waiting} and ${ctx.actor.id} in (r.requester_id, r.owner_id)), '[]'::jsonb))
    from request r join actor person on person.id = r.owner_id
    where ${linked} and ((${waiting}) or (r.answered_at is not null and r.acknowledged is distinct from 'answered'))
    having count(*) > 0
  )`;
}
