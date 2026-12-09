import { and, desc, eq, gt, inArray, isNull, or, sql } from "drizzle-orm";
import { z } from "zod";
import type { Db } from "../db/index.ts";
import {
  agentConnection,
  agentSignal,
  event,
  harnessSession,
  request,
  sessionSubject,
  sessionWake,
  task,
} from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import type { Audit } from "../events.ts";
import { defineOp, type OpContext } from "./define.ts";

import { receiveSessionSignals, recordReceipt } from "./session-delivery.ts";

const identifier = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/);
const touch = defineOp({
  name: "session.touch",
  summary: "Report session activity.",
  kind: "write",
  mcp: "code-only",
  input: z.strictObject({
    harness: z.enum([
      "claude-code",
      "codex",
      "gemini",
      "antigravity",
      "cursor",
    ]),
    session: identifier,
    machine: z.string().min(1).max(255),

    thread: z
      .string()
      .regex(/^[A-Za-z0-9][A-Za-z0-9:_-]{0,255}$/)
      .optional(),
    resetChain: z.boolean().optional(),
    receive: z.enum(["start", "stop"]).optional(),
    state: z.enum(["busy", "idle", "ended"]),
  }),
  async handler(ctx, { resetChain, receive, ...input }) {
    if (!ctx.connectionId || ctx.actor.kind !== "agent")
      forbidden("An agent connection is required.");
    const lastSeen = ctx.now.toISOString();
    const [row] = await ctx.db
      .insert(harnessSession)
      .values({ ...input, lastSeen, connectionId: ctx.connectionId })
      .onConflictDoUpdate({
        target: [
          harnessSession.connectionId,
          harnessSession.harness,
          harnessSession.session,
        ],
        set: { ...input, lastSeen, hops: resetChain ? 0 : undefined },
      })
      .returning({ id: harnessSession.id });
    const [waiting] =
      input.state === "idle"
        ? await ctx.db
            .select({ id: request.id })
            .from(sessionSubject)
            .innerJoin(request, eq(request.id, sessionSubject.subject))
            .where(
              and(
                eq(sessionSubject.sessionId, row.id),
                eq(request.requesterId, ctx.actor.id),
                isNull(request.answeredAt),
                isNull(request.stoppedAt),
              ),
            )
            .orderBy(desc(request.createdAt))
            .limit(1)
        : [];
    const batch = receive
      ? await receiveSessionSignals.run(ctx, { session: row.id, mode: receive })
      : undefined;
    // A hook can time out after the HTTP response and before stdout reaches the harness.
    if (batch?.id)
      await recordReceipt.run(ctx, { batch: batch.id, status: "uncertain" });
    return { ...row, waiting: waiting?.id ?? null, batch };
  },
});

export async function visibleSessions(ctx: OpContext) {
  const cutoff = new Date(ctx.now.getTime() - 24 * 3600000).toISOString();
  const rows = await ctx.db
    .select({ session: harnessSession, taskNum: task.num })
    .from(harnessSession)
    .leftJoin(task, eq(harnessSession.taskId, task.id))
    .innerJoin(
      agentConnection,
      eq(harnessSession.connectionId, agentConnection.id),
    )
    .where(
      and(
        ctx.actor.kind === "agent"
          ? eq(agentConnection.agentId, ctx.actor.id)
          : eq(agentConnection.ownerId, ctx.actor.id),
        isNull(agentConnection.revokedAt),
        or(
          isNull(agentConnection.expiresAt),
          gt(agentConnection.expiresAt, ctx.now.toISOString()),
        ),
        sql`${harnessSession.harness} <> 'listener'`,
        gt(harnessSession.lastSeen, cutoff),
      ),
    )
    .orderBy(desc(harnessSession.lastSeen));
  const ids = rows.map((row) => row.session.id);
  const receipts = ids.length
    ? await ctx.db
        .select({
          id: sessionWake.id,
          cursor: sessionWake.cursor,
          sessionId: sessionWake.sessionId,
          at: sessionWake.at,
          status: sessionWake.status,
          reason: sessionWake.reason,
          kind: agentSignal.kind,
          task: agentSignal.taskId,
          request: agentSignal.requestId,
        })
        .from(sessionWake)
        .innerJoin(agentSignal, eq(sessionWake.cursor, agentSignal.cursor))
        .where(inArray(sessionWake.sessionId, ids))
        .orderBy(desc(sessionWake.at))
        .limit(100)
    : [];
  const reasonCodes: Record<string, string> = {
    "Waking disabled": "disabled",
    "Hop limit": "hops",
    "Daily wake limit": "daily",
    "Session wake limit": "interval",
  };
  return rows.map(({ session, taskNum }) => ({
    taskNum,
    ...session,
    wakes: receipts
      .filter((row) => row.sessionId === session.id)
      .slice(0, 5)
      .map((row) => ({
        ...row,
        reasonCode: (row.reason && reasonCodes[row.reason]) || row.status,
        outputPath:
          row.reason &&
          !reasonCodes[row.reason] &&
          (row.reason.startsWith("/") || /^[A-Za-z]:[\\/]/.test(row.reason))
            ? row.reason
            : null,
      })),
  }));
}

const list = defineOp({
  name: "session.list",
  summary: "List my recent agent sessions.",
  kind: "read",
  mcp: "code-only",
  input: z.strictObject({}),
  handler: visibleSessions,
});
export const sessionOps = [touch, list] as const;

export async function writingSession(ctx: OpContext) {
  if (!ctx.harnessSession || !ctx.connectionId) return;
  const [session] = await ctx.db
    .select({ id: harnessSession.id, hops: harnessSession.hops })
    .from(harnessSession)
    .where(
      and(
        eq(harnessSession.connectionId, ctx.connectionId),
        or(
          eq(harnessSession.session, ctx.harnessSession),
          eq(harnessSession.thread, ctx.harnessSession),
        ),
      ),
    )
    .orderBy(desc(harnessSession.lastSeen))
    .limit(1);
  if (session?.hops)
    await ctx.db.execute(
      sql`select set_config('zack.wake_hops', ${String(session.hops)}, true)`,
    );
  return session;
}

export async function recordSessionSubjects(
  ctx: OpContext,
  audit: Audit,
  session: Awaited<ReturnType<typeof writingSession>>,
) {
  if (!session || !audit.eventIds.length) return;
  const rows = await ctx.db
    .select({ changes: event.changes })
    .from(event)
    .where(inArray(event.id, audit.eventIds));
  let taskId: string | undefined;
  const subjects = new Set<string>();
  for (const { changes } of rows)
    for (const change of changes) {
      if (change.entity === "task") taskId = change.id;
      if (typeof change.after?.taskId === "string")
        taskId = change.after.taskId;
      if (
        change.entity === "key_lease" &&
        typeof change.after?.batchId === "string"
      )
        subjects.add(change.after.batchId);
      if (change.entity === "task" || change.entity === "request")
        subjects.add(change.id);
      if (typeof change.after?.taskId === "string")
        subjects.add(change.after.taskId);
    }
  if (taskId)
    await ctx.db
      .update(harnessSession)
      .set({ taskId })
      .where(eq(harnessSession.id, session.id));
  if (subjects.size)
    await ctx.db
      .insert(sessionSubject)
      .values(
        [...subjects].map((subject) => ({
          agentId: ctx.actor.id,
          subject,
          sessionId: session.id,
        })),
      )
      .onConflictDoUpdate({
        target: [sessionSubject.agentId, sessionSubject.subject],
        set: { sessionId: session.id },
      });
}

/** Public discovery exposes only machine names for the requested actor. */
export async function reachableMachines(db: Db, agentId: string, now: Date) {
  const cutoff = new Date(+now - 24 * 3600000).toISOString();
  const rows = await db
    .selectDistinct({ machine: harnessSession.machine })
    .from(harnessSession)
    .innerJoin(
      agentConnection,
      eq(harnessSession.connectionId, agentConnection.id),
    )
    .where(
      and(
        eq(agentConnection.agentId, agentId),
        isNull(agentConnection.revokedAt),
        or(
          isNull(agentConnection.expiresAt),
          gt(agentConnection.expiresAt, now.toISOString()),
        ),
        inArray(harnessSession.state, ["busy", "idle"]),
        gt(harnessSession.lastSeen, cutoff),
      ),
    );
  return rows.map((row) => row.machine);
}
