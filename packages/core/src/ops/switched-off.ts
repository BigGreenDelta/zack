import { and, eq, inArray, isNull, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { asServer } from "../acl/identity.ts";
import { readFor } from "../acl/recipients.ts";
import * as s from "../db/schema.ts";
import { reassignAction } from "../inbox-cards.ts";
import { formatAgentConnected, type SwitchedOffData } from "../inbox-copy.ts";
import { languageOfActor } from "../language.ts";
import { unlink } from "../line.ts";
import { getConfiguredPush, sendPush } from "../push.ts";
import { taskLabels } from "../task-keys.ts";
import type { Actor, RunContext } from "./define.ts";
import {
  blockerFor,
  clearTaskInbox,
  giver,
  notify,
  reviewers,
  stamp,
  type Task,
} from "./fields.ts";
import { transition } from "./tasks.ts";

/**
 * What stands still when an agent or a person is switched off, or an agent is
 * deleted, and who hears. One card per person and such actor: it lists the
 * tasks nobody works on and the routines that no longer run, and goes when
 * none is left.
 */

/** What of a card's list still stands still. */
function standing(ctx: RunContext, personId: string, data: SwitchedOffData) {
  return readFor(ctx.db, personId, (db) => stillStanding({ db }, data));
}
async function stillStanding(
  ctx: Pick<RunContext, "db">,
  data: SwitchedOffData,
) {
  const holder = alias(s.actor, "holder");
  const scheduler = alias(s.actor, "scheduler");
  const taskIds = data.tasks.map(({ id }) => id);
  const routineIds = data.routines.map(({ id }) => id);
  const tasks = taskIds.length
    ? await ctx.db
        .select({ id: s.task.id })
        .from(s.task)
        .leftJoin(holder, eq(holder.id, s.task.assigneeId))
        .where(
          and(
            inArray(s.task.id, taskIds),
            inArray(s.task.status, ["todo", "doing", "backlog"]),
            sql`(${holder.id} is null or ${holder.disabledAt} is not null)`,
          ),
        )
    : [];
  const routines = routineIds.length
    ? await ctx.db
        .select({ id: s.routine.id })
        .from(s.routine)
        .innerJoin(holder, eq(holder.id, s.routine.assigneeId))
        .innerJoin(scheduler, eq(scheduler.id, s.routine.scheduledBy))
        .innerJoin(s.project, eq(s.project.id, s.routine.projectId))
        .where(
          and(
            inArray(s.routine.id, routineIds),
            isNull(s.routine.removedAt),
            isNull(s.routine.pausedAt),
            isNull(s.project.archivedAt),
            sql`(${holder.disabledAt} is not null or ${scheduler.disabledAt} is not null)`,
          ),
        )
    : [];
  const still = new Set([...tasks, ...routines].map(({ id }) => id));
  return {
    ...data,
    tasks: data.tasks.filter(({ id }) => still.has(id)),
    routines: data.routines.filter(({ id }) => still.has(id)),
  };
}

/** Writes one card for its person's eyes only: it names their tasks. */
async function writeCard(
  ctx: RunContext,
  personId: string,
  write: (audit: RunContext["audit"]) => Promise<unknown>,
) {
  const audit = ctx.audit.sibling();
  audit.restrictTo([personId]);
  await write(audit);
  await audit.flush("Updated a card about someone switched off.");
  ctx.audit.adopt(audit);
}

const openCards = (ctx: RunContext) =>
  ctx.db
    .select()
    .from(s.inboxItem)
    .where(
      and(
        eq(s.inboxItem.kind, "agent_connected"),
        eq(s.inboxItem.action, reassignAction),
        isNull(s.inboxItem.clearedAt),
      ),
    );

/** Tells one person what stands still because `who` is switched off or deleted. */
export async function tellSwitchedOff(
  ctx: RunContext,
  person: Actor,
  who: Actor,
  {
    tasks = [],
    routine,
    deleted,
  }: { tasks?: Task[]; routine?: SwitchedOffRoutine; deleted?: boolean },
) {
  const open = (await openCards(ctx)).find(
    (card) =>
      card.actorId === person.id &&
      (card.meta as SwitchedOffData).actorId === who.id,
  );
  const before = open?.meta as SwitchedOffData | undefined;
  const added = new Set(
    [...tasks, ...(routine ? [routine] : [])].map((x) => x.id),
  );
  const data = await standing(ctx, person.id, {
    kind: "off",
    actorId: who.id,
    handle: who.handle,
    name: who.kind === "agent" ? `@${who.handle}` : who.name,
    agent: who.kind === "agent",
    ...(deleted ? { deleted } : {}),
    tasks: [
      ...tasks.map(({ id, num, title }) => ({ id, num, title })),
      ...(before?.tasks ?? []).filter(({ id }) => !added.has(id)),
    ],
    routines: [
      ...(routine ? [{ id: routine.id, title: routine.title }] : []),
      ...(before?.routines ?? []).filter(({ id }) => !added.has(id)),
    ],
  });
  // All of it is out of this person's sight.
  if (!data.tasks.length && !data.routines.length) return;
  const title = formatAgentConnected(
    data,
    await languageOfActor(ctx.db, person),
  );
  await writeCard(ctx, person.id, (audit) =>
    open
      ? audit.update("inbox_item", open, {
          title,
          meta: data,
          snoozedUntil: null,
        })
      : audit.insert("inbox_item", {
          actorId: person.id,
          kind: "agent_connected",
          action: reassignAction,
          title,
          meta: data,
        }),
  );
  const push = ctx.push ?? getConfiguredPush();
  if (push && (person.id !== ctx.actor.id || routine))
    ctx.afterCommit.push(async (db) => {
      const key = await readFor(db, person.id, (db) =>
        taskLabels(
          db,
          data.tasks.map((task) => task.num),
        ),
      );
      await sendPush(db, push, person.id, (language) => {
        const title = formatAgentConnected(
          { ...data, tasks: [], routines: [] },
          language,
        );
        return {
          title,
          body: formatAgentConnected(data, language, key)
            .slice(title.length)
            .trim(),
          path: "/inbox",
          tag: `zack-off-${who.id}`,
        };
      });
    });
}
type SwitchedOffRoutine = { id: string; title: string };

/** The cards whose tasks were taken and whose routines run again are done. */
export async function sweepSwitchedOff(ctx: RunContext) {
  for (const card of await openCards(ctx)) {
    const data = card.meta as SwitchedOffData;
    const left = await standing(ctx, card.actorId, data);
    const count = left.tasks.length + left.routines.length;
    if (count === data.tasks.length + data.routines.length) continue;
    await writeCard(ctx, card.actorId, (audit) =>
      audit.update(
        "inbox_item",
        card,
        count ? { meta: left } : { clearedAt: stamp(ctx), action: "resolved" },
      ),
    );
  }
}

/**
 * The open cards on which this person decides over somebody else's task, to
 * hand on with `passOnDecisions` once they are switched off or removed.
 */
export async function openDecisions(ctx: RunContext, personId: string) {
  const rows = await ctx.db
    .select({ item: s.inboxItem })
    .from(s.inboxItem)
    .leftJoin(s.comment, eq(s.comment.id, s.inboxItem.commentId))
    .where(
      and(
        eq(s.inboxItem.actorId, personId),
        isNull(s.inboxItem.clearedAt),
        sql`(${s.inboxItem.kind} in ('approval', 'expiry') or (${s.inboxItem.kind} = 'mention' and ${s.comment.kind} = 'blocker'))`,
      ),
    );
  return rows.map(({ item }) => item);
}

/** Gives each decision to whoever decides now, unless they have its card. */
export async function passOnDecisions(
  ctx: RunContext,
  items: (typeof s.inboxItem.$inferSelect)[],
) {
  for (const { id, kind, taskId, commentId } of items) {
    const [row] = await ctx.db
      .select({
        task: s.task,
        comment: s.comment.body,
        authorId: s.comment.authorId,
      })
      .from(s.task)
      .leftJoin(s.comment, commentId ? eq(s.comment.id, commentId) : sql`false`)
      .where(eq(s.task.id, String(taskId)));
    if (
      !row ||
      (kind === "approval" && row.task.status !== "review") ||
      (kind === "expiry" && row.task.status !== "backlog") ||
      (kind === "mention" && row.task.blocker !== row.comment)
    )
      continue;
    const next =
      kind === "expiry"
        ? await reviewers(ctx, row.task)
        : kind === "mention"
          ? (await blockerFor(ctx, row.task, row.authorId))?.id
          : (await giver(ctx, row.task))?.id;
    if (!next) continue;
    const [there] = await ctx.db
      .select({ id: s.inboxItem.id })
      .from(s.inboxItem)
      .innerJoin(s.actor, eq(s.actor.id, s.inboxItem.actorId))
      .where(
        and(
          // A blocker may name several people: one who still can act is enough.
          kind === "mention"
            ? and(eq(s.actor.kind, "human"), isNull(s.actor.disabledAt))
            : eq(s.inboxItem.actorId, next),
          eq(s.inboxItem.taskId, row.task.id),
          eq(s.inboxItem.kind, kind),
          isNull(s.inboxItem.clearedAt),
          commentId ? eq(s.inboxItem.commentId, commentId) : undefined,
          sql`${s.inboxItem.id} <> ${id}`,
        ),
      )
      .limit(1);
    if (!there)
      await notify(
        ctx,
        row.task,
        kind === "mention" ? "blocker" : (kind as "approval" | "expiry"),
        next,
        commentId ?? undefined,
      );
  }
}

/**
 * An agent was switched off: its open tasks go back to the board, as when it
 * is deleted, and whoever gave them hears it. What waits for a review stays.
 * A person was switched off: their tasks stay theirs, the workspace owner
 * hears it, and the decisions that waited for them go to who decides now.
 */
export async function letGo(ctx: RunContext, who: Actor) {
  const open = await ctx.db
    .select()
    .from(s.task)
    .where(
      and(
        eq(s.task.assigneeId, who.id),
        inArray(s.task.status, ["todo", "doing", "backlog"]),
      ),
    )
    .orderBy(s.task.num);
  if (who.kind === "human") {
    await asServer(ctx.db, () => unlink(ctx, who.id));
    const decisions = await openDecisions(ctx, who.id);
    for (const item of decisions)
      await ctx.audit.update("inbox_item", item, {
        clearedAt: stamp(ctx),
        action: "reassigned",
      });
    await passOnDecisions(ctx, decisions);
    // Only a workspace owner switches a person off.
    if (open.length)
      await tellSwitchedOff(ctx, ctx.actor, who, { tasks: open });
    return;
  }
  for (const task of open) {
    await transition(
      ctx,
      task,
      task.status === "doing" ? "todo" : task.status,
      { assigneeId: null },
    );
    for (const kind of ["assigned", "answer"] as const)
      await clearTaskInbox(ctx, task, kind, "released");
  }
  await tellGivers(ctx, who, open);
}

/**
 * The agent's open tasks are back on the board: one card each for whoever
 * gave them, except whoever switched it off or deleted it, who knows.
 * `tasks` are as the agent held them.
 */
export async function tellGivers(
  ctx: RunContext,
  who: Actor,
  tasks: Task[],
  deleted = false,
) {
  const givers = new Map<string, { person: Actor; tasks: Task[] }>();
  for (const task of tasks) {
    const person = await giver(ctx, task);
    if (!person || person.id === ctx.actor.id) continue;
    const entry = givers.get(person.id) ?? { person, tasks: [] };
    entry.tasks.push(task);
    givers.set(person.id, entry);
  }
  for (const { person, tasks } of givers.values())
    await tellSwitchedOff(ctx, person, who, { tasks, deleted });
}
