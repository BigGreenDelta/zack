import {
  and,
  count,
  desc,
  eq,
  inArray,
  isNull,
  lt,
  lte,
  or,
} from "drizzle-orm";
import { z } from "zod";
import * as s from "../db/schema.ts";
import { conflict, forbidden, found } from "../errors.ts";
import { publicSnapshot } from "../events.ts";
import { defineOp } from "./define.ts";
import {
  actorRef,
  daysAfter,
  getActor,
  getTask,
  limit,
  notify,
  recordId,
  searchLike,
  stamp,
  taskRef,
  today,
} from "./fields.ts";
import { publicActor } from "./people.ts";
import { listTasks, transition } from "./tasks.ts";

const prime = defineOp({
  name: "prime",
  summary: "Load my work, project context and writing rules.",
  kind: "read",
  input: z.strictObject({}),
  async handler(ctx) {
    const [tasks, inbox, projects] = await Promise.all([
      listTasks(ctx, { mine: true }),
      ctx.db
        .select({ kind: s.inboxItem.kind, count: count() })
        .from(s.inboxItem)
        .where(
          and(
            eq(s.inboxItem.actorId, ctx.actor.id),
            isNull(s.inboxItem.clearedAt),
          ),
        )
        .groupBy(s.inboxItem.kind),
      ctx.db
        .select({
          slug: s.project.slug,
          name: s.project.name,
          tier: s.project.tier,
          focus: s.project.focus,
          statusText: s.project.statusText,
          statusAt: s.project.statusAt,
        })
        .from(s.project)
        .where(isNull(s.project.archivedAt))
        .orderBy(s.project.sort, s.project.name),
    ]);
    return {
      actor: publicActor(ctx.actor),
      tasks,
      inbox: Object.fromEntries(inbox.map(({ kind, count }) => [kind, count])),
      projects,
      writingRules: [
        "Start each session with prime. Start a task when you begin, mark it done when finished and record follow-ups in the backlog.",
        "Lead with the action. Use short bullets. Agent limits: title 100, body 400, comment 500 characters.",
        "Use confirmed only when your human dictated the exact task. Drafts and suggested edits need human review.",
      ],
    };
  },
});

const search = defineOp({
  name: "search",
  summary: "Search tasks, projects and wiki documents.",
  kind: "read",
  positional: ["query"],
  input: z.strictObject({
    query: z.string().trim().min(1).max(200).describe("Text to find."),
    limit,
  }),
  async handler(ctx, { query, limit }) {
    const max = limit ?? 20;
    const ref = /^(?:z-)?\d{1,10}$/i.test(query)
      ? Number(query.replace(/^z-/i, ""))
      : 0;
    const [tasks, projects, docs] = await Promise.all([
      ctx.db
        .select({ num: s.task.num, title: s.task.title, status: s.task.status })
        .from(s.task)
        .where(
          and(
            inArray(s.task.status, [
              "draft",
              "backlog",
              "todo",
              "doing",
              "review",
              "done",
            ]),
            or(
              ref > 0 && ref <= 2147483647 ? eq(s.task.num, ref) : undefined,
              searchLike(s.task.title, query),
              searchLike(s.task.body, query),
            ),
          ),
        )
        .orderBy(desc(s.task.updatedAt))
        .limit(max),
      ctx.db
        .select({
          slug: s.project.slug,
          name: s.project.name,
          tier: s.project.tier,
        })
        .from(s.project)
        .where(
          and(
            isNull(s.project.archivedAt),
            or(
              searchLike(s.project.name, query),
              searchLike(s.project.slug, query),
              searchLike(s.project.statusText, query),
            ),
          ),
        )
        .orderBy(s.project.name)
        .limit(max),
      ctx.db
        .select({ slug: s.doc.slug, title: s.doc.title })
        .from(s.doc)
        .where(
          and(
            isNull(s.doc.archivedAt),
            or(searchLike(s.doc.title, query), searchLike(s.doc.bodyMd, query)),
          ),
        )
        .orderBy(desc(s.doc.updatedAt))
        .limit(max),
    ]);
    return { tasks, projects, docs };
  },
});

const historyList = defineOp({
  name: "history.list",
  summary: "Read the audit trail.",
  kind: "read",
  input: z.strictObject({
    actor: actorRef.optional(),
    task: taskRef.optional(),
    entity: z.enum(s.entity.enumValues).optional().describe("Entity type."),
    entityId: recordId.optional().describe("Entity UUID."),
    limit,
  }),
  async handler(ctx, { actor, task, entity, entityId, limit }) {
    const author = actor ? await getActor(ctx, actor, false) : undefined;
    const affectedTask = task ? await getTask(ctx, task) : undefined;
    const rows = await ctx.db
      .select({
        id: s.event.id,
        at: s.event.at,
        actor: s.actor.handle,
        actorId: s.event.actorId,
        actorKind: s.actor.kind,
        via: s.event.via,
        op: s.event.op,
        entity: s.event.entity,
        entityId: s.event.entityId,
        before: s.event.before,
        after: s.event.after,
        revertsId: s.event.revertsId,
        summary: s.event.summary,
      })
      .from(s.event)
      .leftJoin(s.actor, eq(s.actor.id, s.event.actorId))
      .where(
        and(
          author ? eq(s.event.actorId, author.id) : undefined,
          entity ? eq(s.event.entity, entity) : undefined,
          entityId ? eq(s.event.entityId, entityId) : undefined,
          affectedTask
            ? or(
                eq(s.event.entityId, affectedTask.id),
                ...[s.event.before, s.event.after].map((snapshot) =>
                  eq(sqlTaskId(snapshot), affectedTask.id),
                ),
              )
            : undefined,
        ),
      )
      .orderBy(desc(s.event.at), desc(s.event.createdAt))
      .limit(limit ?? 100);
    return rows.map(({ before, after, ...row }) => ({
      ...row,
      before: publicSnapshot(before),
      after: publicSnapshot(after),
    }));
  },
});

import { sql } from "drizzle-orm";

const sqlTaskId = (column: typeof s.event.before | typeof s.event.after) =>
  sql<string>`${column}->>'taskId'`;

const revert = defineOp({
  name: "history.revert",
  summary: "Reverse an audited change.",
  kind: "destructive",
  positional: ["id"],
  input: z.strictObject({ id: recordId.describe("Event ID.") }),
  async handler(ctx, { id }) {
    const [row] = await ctx.db
      .select({ event: s.event, author: s.actor.kind })
      .from(s.event)
      .leftJoin(s.actor, eq(s.event.actorId, s.actor.id))
      .where(eq(s.event.id, id));
    const { event, author } = found(row, "Event");
    if (
      ctx.actor.kind === "agent" &&
      (author !== "agent" ||
        event.changes.some(
          (c) => c.entity === "actor" || c.entity === "api_token",
        ))
    ) {
      forbidden(
        "Agents may only revert agent changes outside actor and token management.",
      );
    }
    if (event.op === "actor.provision")
      conflict(
        "A signed-in human's identity cannot be removed through history.",
      );
    for (const change of event.changes) {
      if (change.entity !== "actor" && change.entity !== "api_token") continue;
      const snapshot = change.before ?? change.after;
      const actorId =
        change.entity === "actor" ? change.id : String(snapshot?.actorId);
      const [person] = await ctx.db
        .select()
        .from(s.actor)
        .where(eq(s.actor.id, actorId));
      if (
        ctx.actor.role !== "owner" &&
        person?.id !== ctx.actor.id &&
        person?.ownerId !== ctx.actor.id &&
        !(change.entity === "actor" && snapshot?.ownerId === ctx.actor.id)
      )
        forbidden("You cannot restore or remove this actor or token.");
    }
    const [previous] = await ctx.db
      .select({ id: s.event.id })
      .from(s.event)
      .where(eq(s.event.revertsId, id));
    if (previous) conflict("This event has already been reverted.");
    for (const change of [...event.changes].reverse())
      await ctx.audit.reverse(change);
    const result = await ctx.audit.flush(`Reverted ${event.op}.`, id, {
      entity: event.entity,
      id: event.entityId,
    });
    if (!result) throw new Error("Missing revert audit record.");
    return { id: result.id, revertsId: id };
  },
});

const sweep = defineOp({
  name: "sweep",
  summary: "Move stale tasks and issue expiry notices.",
  kind: "write",
  input: z.strictObject({}),
  async handler(ctx) {
    const result = { backlogged: 0, scheduled: 0, notified: 0, trashed: 0 };
    const date = today(ctx);
    const stale = await ctx.db
      .select()
      .from(s.task)
      .where(
        and(eq(s.task.status, "todo"), lt(s.task.plannedOn, today(ctx, true))),
      );
    for (const task of stale) {
      await transition(ctx, task, "backlog", "sweep");
      await ctx.audit.flush(`Moved stale Z-${task.num} to backlog.`);
      result.backlogged++;
    }
    const due = await ctx.db
      .select()
      .from(s.task)
      .where(and(eq(s.task.status, "backlog"), lte(s.task.dueOn, date)));
    for (const task of due) {
      await transition(ctx, task, "todo", "sweep");
      await ctx.audit.flush(`Scheduled Z-${task.num}.`);
      result.scheduled++;
    }
    const expired = await ctx.db
      .select()
      .from(s.task)
      .where(
        and(eq(s.task.status, "backlog"), lt(s.task.expiresAt, stamp(ctx))),
      );
    for (const task of expired) {
      const [item] = await ctx.db
        .select()
        .from(s.inboxItem)
        .where(
          and(
            eq(s.inboxItem.taskId, task.id),
            eq(s.inboxItem.kind, "expiry"),
            isNull(s.inboxItem.clearedAt),
          ),
        )
        .orderBy(desc(s.inboxItem.createdAt))
        .limit(1);
      if (!item) {
        await notify(ctx, task, "expiry", task.assigneeId ?? task.creatorId);
        await ctx.audit.flush(`Notified about expired Z-${task.num}.`);
        result.notified++;
      } else if (new Date(item.createdAt) <= daysAfter(ctx.now, -7)) {
        await transition(ctx, task, "trash", "sweep");
        await ctx.audit.flush(`Trashed expired Z-${task.num}.`);
        result.trashed++;
      }
    }
    const drafts = await ctx.db
      .select()
      .from(s.task)
      .where(
        and(
          eq(s.task.status, "draft"),
          lt(s.task.createdAt, daysAfter(ctx.now, -14).toISOString()),
        ),
      );
    for (const task of drafts) {
      await transition(ctx, task, "trash", "sweep");
      await ctx.audit.flush(`Trashed stale draft Z-${task.num}.`);
      result.trashed++;
    }
    return result;
  },
});
export const systemOps = [prime, search, historyList, revert, sweep] as const;
