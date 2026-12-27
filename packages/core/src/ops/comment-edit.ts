import { and, eq, inArray, isNull, sql } from "drizzle-orm";
import { z } from "zod";
import { mayEdit, mayRead } from "../acl/recipients.ts";
import * as s from "../db/schema.ts";
import { forbidden, found, OpError } from "../errors.ts";
import { defineOp, type OpContext, type RunContext } from "./define.ts";
import { checkText, human, notify, recordId, type Task } from "./fields.ts";

const input = z.strictObject({
  id: recordId,
  text: z.string().trim().min(1),
  replaces: z.string(),
  editedAt: z.string().nullable(),
});

// Several status receipts and reopening reasons also have kind "comment".
export function ordinaryComment(idea = false) {
  const table = idea ? s.ideaComment : s.comment;
  const entity = idea ? "idea_comment" : "comment";
  const op = idea ? "idea.comment.add" : "comment.add";
  return sql<boolean>`${table.kind} = 'comment'
    and exists (select 1 from event e where e.entity = ${entity}
      and e.entity_id = ${sql.identifier(entity)}.id and e.op = ${op})`;
}

export function editableComment(ctx: OpContext, idea = false) {
  const table = idea ? s.ideaComment : s.comment;
  const writable =
    process.env.ZACK_ACL === "off"
      ? sql`true`
      : idea
        ? sql`${s.ideaComment.ideaId} not in (select acl.below_idea(2))`
        : sql`${s.comment.taskId} not in (select acl.below_task(2))`;
  if (ctx.actor.kind !== "human" || (ctx.via !== "ui" && !ctx.app))
    return sql<boolean>`false`;
  return sql<boolean>`${table.authorId} = ${ctx.actor.id}
    and case when coalesce(current_setting('zack.locked', true), '') = '' then true else ${writable} end
    and ${table.resolvedAt} is null and ${ordinaryComment(idea)}`;
}

async function target(ctx: RunContext, id: string, idea: boolean) {
  human(ctx);
  if (ctx.actor.removedAt || (ctx.via !== "ui" && !ctx.app))
    forbidden("Sign in to Zack to edit comments.");
  const table = idea ? s.ideaComment : s.comment;
  const [row] = await ctx.db
    .select({ comment: table, allowed: editableComment(ctx, idea) })
    .from(table)
    .where(eq(table.id, id));
  const { comment, allowed } = found(row, "Comment");
  if (!allowed) forbidden("You can only edit your own ordinary comments.");
  if ("taskId" in comment) {
    const task = found(
      await ctx.db.query.task.findFirst({
        where: eq(s.task.id, comment.taskId),
      }),
      "Task",
    );
    if (
      task.status === "trash" ||
      !(await mayEdit(ctx.db, ctx.actor.id, "task", task.id))
    )
      forbidden("You cannot edit this task.");
    return { comment, task };
  }
  if (!(await mayEdit(ctx.db, ctx.actor.id, "idea", comment.ideaId)))
    forbidden("You cannot edit this idea.");
  return { comment };
}

// A delivered mention stays delivered even if it was read before undo.
export async function guardCommentUndo(
  ctx: RunContext,
  event: typeof s.event.$inferSelect,
) {
  const edit = event.changes.find(
    (c) =>
      (c.entity === "comment" || c.entity === "idea_comment") &&
      c.before &&
      c.after &&
      c.before.body !== c.after.body,
  );
  if (!edit) return;
  await target(ctx, edit.id, edit.entity === "idea_comment");
  event.changes = event.changes.filter((c) => c.entity !== "inbox_item");
}

async function mentionPeople(
  ctx: RunContext,
  id: string,
  before: string,
  after: string,
  parent: Task | string,
) {
  const handles = (text: string) =>
    new Set(
      Array.from(text.matchAll(/(?<![\w@.+-])@([a-z0-9][a-z0-9-]*)\b/gi), (m) =>
        m[1].toLowerCase(),
      ),
    );
  const old = handles(before);
  const added = [...handles(after)].filter((handle) => !old.has(handle));
  if (!added.length) return;
  const people = await ctx.db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(
      and(
        inArray(s.actor.handle, added),
        eq(s.actor.kind, "human"),
        isNull(s.actor.disabledAt),
        isNull(s.actor.removedAt),
      ),
    );
  const idea = typeof parent === "string";
  const details = idea
    ? await ctx.db.query.idea.findFirst({
        columns: { num: true, title: true },
        where: eq(s.idea.id, parent),
      })
    : undefined;
  for (const person of people) {
    if (
      person.id === ctx.actor.id ||
      !(await mayRead(
        ctx.db,
        person.id,
        idea ? "idea" : "task",
        idea ? parent : parent.id,
      ))
    )
      continue;
    const prior = await ctx.db.query.inboxItem.findFirst({
      where: and(
        eq(s.inboxItem.actorId, person.id),
        eq(s.inboxItem.kind, "mention"),
        eq(idea ? s.inboxItem.ideaCommentId : s.inboxItem.commentId, id),
      ),
    });
    if (prior) continue;
    if (idea) {
      if (!details) continue;
      const { notifyIdeaInbox } = await import("./ideas.ts");
      await notifyIdeaInbox(ctx, {
        kind: "mention",
        actorId: person.id,
        ideaId: parent,
        ideaNum: details.num,
        ideaTitle: details.title,
        ideaCommentId: id,
      });
    } else await notify(ctx, parent, "mention", person.id, id);
  }
}

function edit<N extends "comment.edit" | "idea.comment.edit">(name: N) {
  return defineOp({
    name,
    kind: "write",
    mcp: "code-only",
    summary: "Edit your own comment in Zack.",
    input,
    async handler(ctx, { id, text, replaces, editedAt }) {
      checkText(ctx, "comment", text);
      const { comment, task } = await target(
        ctx,
        id,
        name === "idea.comment.edit",
      );
      if (comment.body !== replaces || comment.editedAt !== editedAt)
        throw new OpError(
          "conflict",
          "This comment changed while you were editing it.",
          undefined,
          {
            commentConflict: {
              current: comment.body,
              editedAt: comment.editedAt,
              draft: text,
            },
          },
        );
      if (comment.body === text) return comment;
      const values = {
        body: text,
        editedAt: new Date(
          Math.max(
            ctx.now.getTime(),
            Date.parse(editedAt ?? comment.createdAt) + 1,
          ),
        ).toISOString(),
      };
      const result = task
        ? await ctx.audit.update("comment", comment, values)
        : await ctx.audit.update("idea_comment", comment, values);
      await mentionPeople(ctx, id, comment.body, text, task ?? comment.ideaId);
      return result;
    },
  });
}
export const commentEditOps = [
  edit("comment.edit"),
  edit("idea.comment.edit"),
] as const;
