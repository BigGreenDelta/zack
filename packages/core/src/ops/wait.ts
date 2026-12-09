import { createHash } from "node:crypto";
import { and, asc, eq, gt, sql } from "drizzle-orm";
import { readAreas } from "../areas.ts";
import type { LiveEvent } from "../contract.ts";
import { visibleRequest } from "../db/record-areas.ts";
import { agentSignal, request, task } from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import type { RunContext } from "./define.ts";
import { keyRequesterStatus } from "./key-reviews.ts";
import {
  keyBatchRef,
  requestParticipant,
  requestTaskVisibility,
} from "./request-access.ts";

/** Subscribe before reading, so a commit between the query and sleep cannot be missed. */
export async function waitForUpdate<T>(
  ctx: RunContext,
  seconds: number,
  matches: (event: LiveEvent) => boolean,
  read: () => Promise<T>,
  remaining: (value: T) => number,
) {
  const end = Date.now() + seconds * 1000;
  let wake: (() => void) | undefined;
  let changed = false;
  const unsubscribe = ctx.bus?.subscribe((event) => {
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
      if (ms <= 0 || ctx.signal?.aborted) {
        await ctx.revalidate?.();
        return result;
      }
      if (changed) continue;
      await new Promise<void>((resolve) => {
        const finish = () => {
          clearTimeout(timer);
          ctx.signal?.removeEventListener("abort", finish);
          wake = undefined;
          resolve();
        };
        const timer = setTimeout(finish, Math.min(ms, 2000));
        wake = finish;
        ctx.signal?.addEventListener("abort", finish, { once: true });
      });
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
  const events = await waitForUpdate(
    ctx,
    seconds,
    () => true,
    async () => {
      // Run approvals and key reviews stay hidden while their area is off.
      const hidden = visibleRequest(await readAreas(ctx.db));
      return ctx.db
        .select({
          cursor: agentSignal.cursor,
          kind: agentSignal.kind,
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
            requestTaskVisibility(ctx, agentSignal.taskId),
            // A signal for one installation reaches only its session.
            sql`(${agentSignal.connectionId} is null or ${agentSignal.connectionId} = ${ctx.connectionId ?? null})`,
            // A hand-over and its replies reach only who may read it now.
            sql`(${agentSignal.kind} not in ('handoff', 'request_follow_up') or exists (
              select 1 from ${request} where ${request.id} = ${agentSignal.requestId}
                and ${requestParticipant({ ...ctx, now: ctx.clock?.() ?? ctx.now })}
            ))`,
            hidden && sql`(${request.id} is null or ${hidden})`,
          ),
        )
        .orderBy(asc(agentSignal.cursor))
        .limit(50);
    },
    (rows) => (rows.length ? 0 : Infinity),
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
      );
      return { ...event, requestId: keyBatch, outcome: keys };
    }),
  );
  return { cursor: events.at(-1)?.cursor ?? since, batchId, events: outcomes };
}
