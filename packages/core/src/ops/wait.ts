import { and, asc, eq, gt } from "drizzle-orm";
import { z } from "zod";
import type { LiveEvent } from "../contract.ts";
import { agentSignal, request, task } from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import { defineOp, type RunContext } from "./define.ts";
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

export const agentWait = defineOp({
  name: "agent.wait",
  kind: "read",
  summary:
    "Wait for the next events addressed to your agent. Save the returned cursor.",
  input: z.strictObject({
    since: z.number().int().nonnegative().default(0),
    seconds: z.number().int().min(0).max(12).default(12),
  }),
  async handler(ctx, { since, seconds }) {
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
  },
});
