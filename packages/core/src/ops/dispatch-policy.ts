import {
  and,
  desc,
  eq,
  exists,
  isNotNull,
  isNull,
  or,
  type SQLWrapper,
  sql,
} from "drizzle-orm";
import * as s from "../db/schema.ts";
import type { OpContext } from "./define.ts";
import type { Task } from "./fields.ts";

type Field = "assigneeId" | "projectId" | "title" | "body" | "runPreference";

// The audit trail also covers existing tasks, draft suggestions and compound writes.
function latestChange(
  taskId: string | SQLWrapper,
  fields: Field[],
  select: SQLWrapper,
) {
  return sql`(
    select ${select}
    from ${s.event} e
    cross join lateral jsonb_array_elements(e.changes) with ordinality as c(change, position)
    where c.change->>'entity' = 'task'
      and c.change->>'id' = (${taskId})::text
      and (${sql.join(
        fields.map(
          (field) =>
            sql`c.change->'before'->>${field} is distinct from c.change->'after'->>${field}`,
        ),
        sql` or `,
      )})
    order by e.created_at desc, e.at desc, e.id desc, c.position desc
    limit 1
  )`;
}

const notInferred = sql`(c.change->'before'->>'id' is not null or c.change->'after'->>'sourceId' is null)`;
// Text counts as a person's own unless they only approved it: an applied
// suggestion, a revert, a click on an agent's proposal.
const ownWords = sql`e.op not in ('suggestion.apply', 'history.revert') and not e.proposed and ${notInferred}`;

export function humanAssignment(taskId: string | SQLWrapper) {
  return sql<boolean>`exists (
    select 1 from ${s.actor} a
    where a.kind = 'human' and a.id = ${latestChange(taskId, ["assigneeId", "runPreference"], sql`case when ${notInferred} then e.actor_id end`)}
  )`;
}

/**
 * An agent that takes only its person's work runs a task only when that
 * person made the latest assignment; anyone's work is an explicit choice.
 */
export function ownerAllows(
  taskId: string | SQLWrapper,
  agentId: string | SQLWrapper,
) {
  return sql<boolean>`not exists (
    select 1 from ${s.actor} ag
    where ag.id = (${agentId})::uuid and ag.work_from = 'owner'
      and ag.owner_id is distinct from ${latestChange(taskId, ["assigneeId", "runPreference"], sql`case when ${notInferred} then e.actor_id end`)}
  )`;
}

export const assignmentEvent = (taskId: string | SQLWrapper) =>
  latestChange(taskId, ["assigneeId", "projectId", "runPreference"], sql`e.id`);

export async function assignmentScope(ctx: Pick<OpContext, "db">, task: Task) {
  const [record] = await ctx.db
    .select({
      human: humanAssignment(task.id),
      owner: ownerAllows(task.id, s.task.assigneeId),
      scope: sql<string | null>`${assignmentEvent(task.id)}`,
    })
    .from(s.task)
    .where(eq(s.task.id, task.id));
  return record;
}

function humanText(taskId: string | SQLWrapper, field: "title" | "body") {
  return sql<boolean>`exists (
    select 1 from ${s.actor} a
    where a.kind = 'human' and a.id = ${latestChange(
      taskId,
      [field],
      sql`case when ${ownWords} then e.actor_id end`,
    )}
  )`;
}

// Options change as one list, so the selected one is traced to whoever added it.
function humanAnswer(taskId: string | SQLWrapper) {
  const listed = (side: "before" | "after") =>
    sql`coalesce(c.change->${sql.raw(`'${side}'`)}->'options' @> to_jsonb(${s.task.answer}), false)`;
  return sql<boolean>`exists (
    select 1 from ${s.actor} a where a.kind = 'human' and a.id = ${s.task.answerBy}
  ) and exists (
    select 1 from ${s.actor} a
    where a.kind = 'human' and a.id = (
      select case when ${ownWords} then e.actor_id end
      from ${s.event} e
      cross join lateral jsonb_array_elements(e.changes) with ordinality as c(change, position)
      where c.change->>'entity' = 'task'
        and c.change->>'id' = (${taskId})::text
        and ${listed("after")} and not ${listed("before")}
      order by e.created_at desc, e.at desc, e.id desc, c.position desc
      limit 1
    )
  )`;
}

function humanComments(
  ctx: Pick<OpContext, "db">,
  taskId: string | SQLWrapper,
) {
  return ctx.db
    .select({ body: s.comment.body })
    .from(s.comment)
    .innerJoin(s.actor, eq(s.actor.id, s.comment.authorId))
    .where(
      and(
        sql`${s.comment.taskId} = (${taskId})::uuid`,
        eq(s.actor.kind, "human"),
        eq(s.comment.kind, "comment"),
        sql`not exists (
          select 1 from ${s.event} e
          cross join lateral jsonb_array_elements(e.changes) as c(change)
          where e.proposed
            and c.change->>'entity' = 'comment'
            and c.change->>'id' = ${s.comment.id}::text
        )`,
      ),
    );
}

export function hasRunInstructions(ctx: Pick<OpContext, "db">) {
  return or(
    humanText(s.task.id, "title"),
    and(isNotNull(s.task.body), humanText(s.task.id, "body")),
    and(isNotNull(s.task.answer), humanAnswer(s.task.id)),
    exists(humanComments(ctx, s.task.id)),
  );
}

export async function runInstructions(ctx: Pick<OpContext, "db">, task: Task) {
  const [fields] = await ctx.db
    .select({
      title: humanText(task.id, "title"),
      body: humanText(task.id, "body"),
      answer: humanAnswer(task.id),
    })
    .from(s.task)
    .where(eq(s.task.id, task.id));
  const comments = await humanComments(ctx, task.id)
    .orderBy(desc(s.comment.createdAt), desc(s.comment.id))
    .limit(10);
  return {
    // An earlier assignee’s notes are context. The human-authored instructions still gate execution.
    ...(task.stand ? { stand: task.stand } : {}),
    ...(task.clarifications?.length
      ? { clarifications: task.clarifications }
      : {}),
    title: fields.title ? task.title : null,
    body: fields.body ? task.body : null,
    answer: fields.answer ? task.answer : null,
    comments: comments.reverse().map(({ body }) => body),
  };
}

export function readyTask(agentId: string | SQLWrapper) {
  return and(
    sql`${s.task.assigneeId} = (${agentId})::uuid`,
    eq(s.task.weight, "easy"),
    isNull(s.task.uncertainRunId),
    sql`${s.task.status} in ('todo', 'doing')`,
    sql`${s.task.blocker} is null`,
    sql`(coalesce(cardinality(${s.task.options}), 0) = 0 or ${s.task.answer} is not null)`,
    sql`${s.project.archivedAt} is null`,
  );
}

export function dispatchableTask(agentId: string | SQLWrapper) {
  return and(
    readyTask(agentId),
    humanAssignment(s.task.id),
    ownerAllows(s.task.id, agentId),
  );
}

export async function instructionsForDispatch(
  ctx: Pick<OpContext, "db">,
  task: Task,
) {
  const assignment = await assignmentScope(ctx, task);
  if (!assignment.human || !assignment.scope)
    return { rejected: "assignment" as const };
  if (!assignment.owner) return { rejected: "owner" as const };
  const instructions = await runInstructions(ctx, task);
  if (
    !instructions.title &&
    !instructions.body &&
    !instructions.answer &&
    !instructions.comments.length
  )
    return { rejected: "instructions" as const };
  return { scope: assignment.scope, instructions };
}
