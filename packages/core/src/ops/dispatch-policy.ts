import { and, desc, eq, type SQLWrapper, sql } from "drizzle-orm";
import * as s from "../db/schema.ts";
import type { RunContext } from "./define.ts";
import type { Task } from "./fields.ts";

type Field = "assigneeId" | "projectId" | "title" | "body";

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
    where a.kind = 'human' and a.id = ${latestChange(taskId, ["assigneeId"], sql`case when ${notInferred} then e.actor_id end`)}
  )`;
}

const scope = (taskId: string) =>
  latestChange(taskId, ["assigneeId", "projectId"], sql`e.id`);

export async function assignmentScope(ctx: RunContext, task: Task) {
  const [record] = await ctx.db
    .select({
      human: humanAssignment(task.id),
      scope: sql<string | null>`${scope(task.id)}`,
    })
    .from(s.task)
    .where(eq(s.task.id, task.id));
  return record;
}

function humanText(task: Task, field: "title" | "body") {
  return sql<boolean>`exists (
    select 1 from ${s.actor} a
    where a.kind = 'human' and a.id = ${latestChange(
      task.id,
      [field],
      sql`case when ${ownWords} then e.actor_id end`,
    )}
  )`;
}

// Options change as one list, so the selected one is traced to whoever added it.
function humanAnswer(task: Task) {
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
        and c.change->>'id' = ${task.id}::text
        and ${listed("after")} and not ${listed("before")}
      order by e.created_at desc, e.at desc, e.id desc, c.position desc
      limit 1
    )
  )`;
}

export async function runInstructions(ctx: RunContext, task: Task) {
  const [fields] = await ctx.db
    .select({
      title: humanText(task, "title"),
      body: humanText(task, "body"),
      answer: humanAnswer(task),
    })
    .from(s.task)
    .where(eq(s.task.id, task.id));
  const comments = await ctx.db
    .select({ body: s.comment.body })
    .from(s.comment)
    .innerJoin(s.actor, eq(s.actor.id, s.comment.authorId))
    .where(
      and(
        eq(s.comment.taskId, task.id),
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
    )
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
