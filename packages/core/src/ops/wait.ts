import { createHash } from "node:crypto";
import { and, asc, desc, eq, getTableColumns, gt, sql } from "drizzle-orm";
import { rightsChanged } from "../acl/rights.ts";
import type { LiveEvent } from "../contract.ts";
import { agentSignal, event, request, task } from "../db/schema.ts";
import { remainingTime } from "../deadline.ts";
import { forbidden } from "../errors.ts";
import { taskLabels } from "../task-keys.ts";
import type { RunContext } from "./define.ts";
import { keyRequesterStatus } from "./key-reviews.ts";
import { readableSignals } from "./recipients.ts";
import { keyBatchRef } from "./request-access.ts";

/** One event may change several objects. Match the task's own before/after
 * entry, including when a request or a sweep was the primary audit object. */
export function taskSignalTransition(
  focus: "task-answer" | "task-end",
  current = false,
) {
  const change =
    focus === "task-answer"
      ? sql`item->'before'->>'answer' is distinct from item->'after'->>'answer'
      and item->'after'->>'answer' is not null
      ${current ? sql`and item->'after'->>'answer' = ${task.answer}` : sql.empty()}`
      : sql`item->'before'->>'status' is distinct from item->'after'->>'status'
      and item->'after'->>'status' in ('done','trash')
      ${
        current
          ? sql`and item->'after'->>'status' = ${task.status}::text
        and (case when ${task.status} = 'done' then item->'after'->>'doneAt' else item->'after'->>'trashedAt' end)::timestamptz is not distinct from
        (case when ${task.status} = 'done' then ${task.doneAt} else ${task.trashedAt} end)`
          : sql.empty()
      }`;
  return sql`${agentSignal.kind} = 'task' and exists (
    select 1 from ${event} cross join lateral jsonb_array_elements(${event.changes}) as changes(item)
    where ${event.id} = ${agentSignal.sourceEventId} and item->>'entity' = 'task'
      and item->>'id' = ${agentSignal.taskId}::text and ${change}
  )`;
}

/** The result and cursor share a snapshot. Key decisions point to the review
 * card that settled the public batch, including cards no longer on its leases. */
export async function outcomeCursor(
  ctx: RunContext,
  id: string,
  keyBatch = false,
) {
  const rows = await ctx.db
    .select(getTableColumns(agentSignal))
    .from(agentSignal)
    .innerJoin(request, eq(request.id, agentSignal.requestId))
    .where(
      and(
        eq(agentSignal.agentId, ctx.actor.id),
        eq(agentSignal.kind, "outcome"),
        keyBatch ? eq(keyBatchRef, id) : eq(request.id, id),
      ),
    )
    .orderBy(desc(agentSignal.cursor));
  return (await readableSignals(ctx, rows))[0]?.cursor ?? null;
}

/** Subscribe before reading, so a commit between the query and sleep cannot be missed. */
export async function waitForUpdate<T>(
  ctx: RunContext,
  seconds: number,
  matches: (event: LiveEvent) => boolean,
  read: () => Promise<T>,
  remaining: (value: T) => number,
) {
  // Code Mode has a shorter wall clock than the normal long poll. Leave
  // room to revalidate, resolve the event payload and return the cursor.
  const budget = ctx.deadline
    ? Math.max(0, remainingTime(ctx.deadline) - 1000)
    : Infinity;
  const end = Date.now() + Math.min(seconds * 1000, budget);
  const signal =
    ctx.deadline && ctx.signal
      ? AbortSignal.any([ctx.signal, ctx.deadline.signal])
      : (ctx.deadline?.signal ?? ctx.signal);
  let wake: (() => void) | undefined;
  let changed = false;
  // The reader's rights changed: what comes next needs the new ones.
  let ended = false;
  const unsubscribe = ctx.bus?.subscribe((event) => {
    if (rightsChanged(event, ctx.actor)) {
      ended = true;
      wake?.();
    }
    if (matches(event)) {
      changed = true;
      wake?.();
    }
  });
  try {
    for (;;) {
      changed = false;
      const result = await read();
      const ms = Math.min(end - Date.now(), remaining(result));
      if (ms <= 0 || ended || signal?.aborted) {
        await ctx.revalidate?.();
        return result;
      }
      if (changed) continue;
      const pause = ctx.pause ?? ((wait) => wait());
      const sleep = new Promise<void>((resolve) => {
        const finish = () => {
          clearTimeout(timer);
          signal?.removeEventListener("abort", finish);
          wake = undefined;
          resolve();
        };
        const timer = setTimeout(finish, Math.min(ms, 2000));
        wake = finish;
        signal?.addEventListener("abort", finish, { once: true });
      });
      await pause(() => sleep);
      if (ended) return result;
    }
  } finally {
    unsubscribe?.();
  }
}

export async function waitForAgentEvents(
  ctx: RunContext,
  since: number,
  seconds: number,
) {
  if (ctx.actor.kind !== "agent") forbidden("Sign in as the waiting agent.");
  const rows = await waitForUpdate(
    ctx,
    seconds,
    () => true,
    async () =>
      ctx.db
        .select({
          cursor: agentSignal.cursor,
          kind: agentSignal.kind,
          taskId: agentSignal.taskId,
          key: agentSignal.key,
          keyBatchId: agentSignal.keyBatchId,
          sourceEventId: agentSignal.sourceEventId,
          connectionId: agentSignal.connectionId,
          actorId: agentSignal.actorId,
          message: agentSignal.message,
          task: task.num,
          requestId: agentSignal.requestId,
          keyBatch: keyBatchRef,
          outcome: {
            id: request.id,
            answer: request.answer,
            answerText: request.answerText,
            evidence: request.evidence,
            verdict: request.verdict,
            selections: request.selections,
            decision: request.decision,
            withdrawn: sql<
              typeof request.$inferSelect.question.withdrawal | null
            >`${request.question}->'withdrawal'`,
            fallbackAt: request.fallbackAt,
            fallback: sql<
              string | null
            >`case when ${request.fallbackAt} is not null then ${request.question}->>'fallback' end`,
            returned: sql<
              string | null
            >`case when ${request.targetId} is null and ${request.handoff}->>'returnedAt' is not null then ${request.question}->>'blocker' end`,
          },
        })
        .from(agentSignal)
        .leftJoin(task, eq(task.id, agentSignal.taskId))
        .leftJoin(
          request,
          and(
            eq(request.id, agentSignal.requestId),
            eq(request.requesterId, ctx.actor.id),
            eq(agentSignal.kind, "outcome"),
          ),
        )
        .where(
          and(
            eq(agentSignal.agentId, ctx.actor.id),
            gt(agentSignal.cursor, since),
          ),
        )
        .orderBy(asc(agentSignal.cursor))
        .limit(50),
    (rows) => (rows.length ? 0 : Infinity),
  );
  const last = rows.at(-1)?.cursor ?? since;
  // Each signal passes its subject's check now (rule E); the cursor still
  // moves past what was dropped.
  const visible = await readableSignals(
    { ...ctx, now: ctx.clock?.() ?? ctx.now },
    rows,
  );
  const key = await taskLabels(
    ctx.db,
    visible.map((event) => event.task),
  );
  const events = visible.map(
    ({ taskId: _t, key: _k, connectionId: _c, ...event }) => {
      if (!event.task) return event;
      const taskKey = key(event.task);
      // Only the generated header and command. The mention excerpt is user text.
      if (event.kind === "mention" || event.kind === "blocker")
        event.message = event.message.replace(
          /(^A task blocking |^(?:@\S+|Zack) (?:wrote |mentioned you on )|^| · read (?:task\.get|comment\.list) )Z-(\d+)(?=:| is no longer blocked| was closed|$)/g,
          (ref, lead, num) =>
            Number(num) === event.task ? lead + taskKey : ref,
        );
      if (event.kind === "takeover")
        event.message = event.message.replace(
          `Task ${event.task} taken over`,
          `Task ${taskKey} taken over`,
        );
      return { ...event, taskKey };
    },
  );
  const batchId = events.length
    ? createHash("sha256")
        .update(
          JSON.stringify([ctx.actor.id, events.map((event) => event.cursor)]),
        )
        .digest("hex")
    : null;
  const outcomes = await Promise.all(
    events.map(async ({ keyBatch, ...event }) => {
      if (!keyBatch) return event;
      const keys = await keyRequesterStatus(
        ctx.db,
        keyBatch,
        ctx.actor.id,
        ctx.clock?.() ?? ctx.now,
        ctx.origin,
      );
      return { ...event, requestId: keyBatch, outcome: keys };
    }),
  );
  return { cursor: last, batchId, events: outcomes };
}
