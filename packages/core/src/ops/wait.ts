import { and, asc, eq, gt, sql } from "drizzle-orm";
import type { LiveEvent } from "../contract.ts";
import { agentSignal, request, task } from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import type { RunContext } from "./define.ts";
import { requestTaskVisibility } from "./request-access.ts";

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
    () =>
      ctx.db
        .select({
          cursor: agentSignal.cursor,
          kind: agentSignal.kind,
          message: agentSignal.message,
          task: task.num,
          requestId: agentSignal.requestId,
          outcome: {
            id: request.id,
            answer: request.answer,
            evidence: request.evidence,
            verdict: request.verdict,
            selections: request.selections,
            decision: request.decision,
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
          ),
        )
        .orderBy(asc(agentSignal.cursor))
        .limit(50),
    (rows) => (rows.length ? 0 : Infinity),
  );
  return { cursor: events.at(-1)?.cursor ?? since, events };
}
