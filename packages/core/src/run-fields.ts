import { and, eq, isNull } from "drizzle-orm";
import { agentRun } from "./db/schema.ts";
import type { OpContext } from "./ops/define.ts";

/**
 * A run's pointers into requests and signals. They stay on the server:
 * run operations and history leave them out, and run.continue hands out
 * only the answer it checked (resumeReadable).
 */
export const internalRunFields = [
  "resumeAnswer",
  "waitingRequestId",
  "resumeSignalCursor",
  "listenAfter",
  "connectionId",
] as const;

type Internal = (typeof internalRunFields)[number];
export type PublicRun<T> =
  T extends Partial<Record<Internal, unknown>> ? Omit<T, Internal> : T;

export function publicRun<T>(row: T): PublicRun<T> {
  if (!row || typeof row !== "object") return row as PublicRun<T>;
  const rest = { ...row } as Record<string, unknown>;
  for (const field of internalRunFields) delete rest[field];
  return rest as PublicRun<T>;
}

/**
 * The running run a filing (request, key request) belongs to: this agent's
 * run on the task, started from the caller's session. agent_run.connectionId
 * is the connection that called run.start; the runner and the harness it
 * launches share their installation's credential. Without a connection on
 * either side (a server-side run, a zk_ token) both are null and match.
 * Another installation's filing on the same task belongs to no run.
 */
export function sessionRun(
  ctx: Pick<OpContext, "db" | "actor" | "connectionId">,
  taskId: string,
) {
  return ctx.db.query.agentRun.findFirst({
    where: and(
      eq(agentRun.taskId, taskId),
      eq(agentRun.agentId, ctx.actor.id),
      eq(agentRun.state, "running"),
      ctx.connectionId
        ? eq(agentRun.connectionId, ctx.connectionId)
        : isNull(agentRun.connectionId),
    ),
  });
}
