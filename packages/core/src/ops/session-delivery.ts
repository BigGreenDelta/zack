import { randomUUID } from "node:crypto";
import {
  and,
  asc,
  count,
  eq,
  gt,
  gte,
  inArray,
  isNull,
  lt,
  notExists,
  or,
  sql,
} from "drizzle-orm";
import { z } from "zod";
import { readAreas } from "../areas.ts";
import { visibleRequest } from "../db/record-areas.ts";
import {
  actor,
  agentConnection,
  agentRun,
  agentSignal,
  event,
  harnessSession,
  request as requestRow,
  runSignalReceipt,
  sessionSignal,
  sessionSubject,
  sessionWake,
  worker,
} from "../db/schema.ts";
import { forbidden, found } from "../errors.ts";
import { defineOp } from "./define.ts";
import { getTask, recordId, taskRef } from "./fields.ts";
import { authorizedRelease } from "./handoff-consent.ts";
import { requestTaskVisibility } from "./request-access.ts";
import { visibleSessions } from "./sessions.ts";

export const receiveSessionSignals = defineOp({
  name: "session.receive",
  summary: "Claim addressed updates.",
  kind: "write",
  mcp: "code-only",
  input: z.strictObject({
    session: recordId,
    request: recordId.optional(),
    task: taskRef.optional(),
    cursors: z.array(z.number().int().positive()).max(500).optional(),
    mode: z.enum(["start", "stop", "runner", "wait"]),
  }),
  async handler(ctx, { session, mode, cursors, request, task }) {
    const sessions = await visibleSessions(ctx);
    const target = found(
      sessions.find(
        (row) => row.id === session && row.connectionId === ctx.connectionId,
      ),
      "Session",
    );
    if (ctx.actor.kind !== "agent")
      forbidden("An agent connection is required.");
    const start = mode === "start";
    const [connection] = await ctx.db
      .select()
      .from(agentConnection)
      .where(eq(agentConnection.id, target.connectionId));
    const enabled = ctx.actor.wakeEnabled && connection.wakeEnabled;
    const workers = await ctx.db
      .select({ machine: worker.machine })
      .from(worker)
      .where(
        and(
          eq(worker.agentId, ctx.actor.id),
          eq(worker.state, "ready"),
          gt(worker.lastSeen, new Date(+ctx.now - 40000).toISOString()),
        ),
      );
    const fallback = sessions.find(
      (row) =>
        row.state === "idle" &&
        workers.some((worker) => worker.machine === row.machine),
    );
    const taskId =
      task === undefined ? undefined : (await getTask(ctx, task)).id;
    const visible = visibleRequest(await readAreas(ctx.db));
    const match = and(
      // Managed runs use their dedicated lease, answer snapshot and receipt.
      notExists(
        ctx.db
          .select({ id: runSignalReceipt.runId })
          .from(runSignalReceipt)
          .where(eq(runSignalReceipt.cursor, agentSignal.cursor)),
      ),
      notExists(
        ctx.db
          .select({ id: agentRun.id })
          .from(agentRun)
          .where(
            and(
              eq(agentRun.agentId, ctx.actor.id),
              eq(agentRun.resumeSignalCursor, agentSignal.cursor),
            ),
          ),
      ),
      notExists(
        ctx.db
          .select({ id: requestRow.id })
          .from(requestRow)
          .innerJoin(agentRun, eq(agentRun.id, requestRow.runId))
          .where(
            and(
              eq(requestRow.id, agentSignal.requestId),
              eq(agentRun.agentId, ctx.actor.id),
            ),
          ),
      ),
      requestTaskVisibility(ctx, agentSignal.taskId),
      sql`(${agentSignal.kind} <> 'handoff' or ${authorizedRelease(ctx.now, agentSignal.requestId)})`,
      visible
        ? sql`not exists (select 1 from ${requestRow} where ${requestRow.id} = ${agentSignal.requestId} and not (${visible}))`
        : undefined,
      eq(agentSignal.agentId, ctx.actor.id),
      request ? eq(agentSignal.requestId, request) : undefined,
      taskId ? eq(agentSignal.taskId, taskId) : undefined,
      cursors ? inArray(agentSignal.cursor, cursors) : undefined,
    );
    const pending = await ctx.db
      .select({
        signal: agentSignal,
        // Existing takeover outcomes predate sender attribution. A request
        // has one final answer, whose signer is recorded in its audit event.
        sender: sql<
          string | null
        >`coalesce(${actor.handle}, case when ${agentSignal.kind} = 'outcome' and ${agentSignal.message} = 'request.answer · read request.wait' then (
          select signer.handle from ${event} join ${actor} signer on signer.id = ${event.actorId}
          where ${event.entity} = 'request' and ${event.entityId} = ${agentSignal.requestId} and ${event.op} = 'request.answer'
          order by ${event.at} desc limit 1
        ) end)`,
      })
      .from(agentSignal)
      .leftJoin(actor, eq(actor.id, agentSignal.actorId))
      .leftJoin(sessionSignal, eq(sessionSignal.cursor, agentSignal.cursor))
      .where(
        and(
          match,
          or(
            isNull(sessionSignal.cursor),
            start
              ? inArray(sessionSignal.status, ["deferred", "failed"])
              : undefined,
            start
              ? and(
                  eq(sessionSignal.status, "claimed"),
                  lt(
                    sessionSignal.at,
                    new Date(+ctx.now - 3600000).toISOString(),
                  ),
                )
              : undefined,
          ),
        ),
      )
      .orderBy(asc(agentSignal.cursor));
    if (!pending.length) {
      const known =
        (request || taskId) &&
        (
          await ctx.db
            .select({ id: agentSignal.cursor })
            .from(agentSignal)
            .where(match)
            .limit(1)
        ).length;
      return { id: null, events: [], known: !!known, enabled };
    }
    const bindings = await ctx.db
      .select()
      .from(sessionSubject)
      .where(eq(sessionSubject.agentId, ctx.actor.id));
    const map = new Map(bindings.map((row) => [row.subject, row.sessionId]));
    const midnight = new Date(ctx.now);
    midnight.setUTCHours(0, 0, 0, 0);
    const [daily] = await ctx.db
      .select({ n: count() })
      .from(sessionWake)
      .innerJoin(agentSignal, eq(agentSignal.cursor, sessionWake.cursor))
      .where(
        and(
          eq(agentSignal.agentId, ctx.actor.id),
          gte(sessionWake.at, midnight.toISOString()),
          inArray(sessionWake.mode, ["runner", "stop", "wait"]),
          inArray(sessionWake.status, ["claimed", "failed", "delivered"]),
        ),
      );
    const [recent] = await ctx.db
      .select({ id: sessionWake.id })
      .from(sessionWake)
      .where(
        and(
          eq(sessionWake.sessionId, session),
          gt(sessionWake.at, new Date(+ctx.now - 60000).toISOString()),
          inArray(sessionWake.mode, ["runner", "stop", "wait"]),
          inArray(sessionWake.status, ["claimed", "failed", "delivered"]),
        ),
      )
      .limit(1);
    let hops = 0;
    const events = [];
    const batches = new Map<string | null, string>();
    for (const { signal, sender } of pending) {
      const bound =
        map.get(signal.requestId ?? "") ?? map.get(signal.taskId ?? "");
      const origin = sessions.find((row) => row.id === bound);
      const addressed = signal.machine
        ? sessions.find(
            (row) => row.machine === signal.machine && row.state === "idle",
          )
        : undefined;
      if (!origin && signal.machine && signal.machine !== target.machine)
        continue;
      if (
        (
          origin ??
          addressed ??
          fallback ??
          (mode !== "runner" ? target : undefined)
        )?.id !== session
      )
        continue;
      if (mode === "runner" && target.state === "busy") continue;
      const reason = start
        ? null
        : !enabled
          ? "Waking disabled"
          : signal.hops >= 8
            ? "Hop limit"
            : daily.n >= 20
              ? "Daily wake limit"
              : recent &&
                  !(
                    signal.kind === "outcome" &&
                    signal.requestId &&
                    map.get(signal.requestId) === session
                  )
                ? "Session wake limit"
                : null;
      let id = batches.get(reason);
      if (!id) {
        id = randomUUID();
        batches.set(reason, id);
        await ctx.db.insert(sessionWake).values({
          id,
          sessionId: session,
          cursor: signal.cursor,
          at: ctx.now.toISOString(),
          mode,
          status: reason ? "deferred" : "claimed",
          reason,
        });
      }
      const receipt = {
        sessionId: session,
        batch: id,
        at: ctx.now.toISOString(),
        status: reason ? "deferred" : "claimed",
        reason,
      };
      await ctx.db
        .insert(sessionSignal)
        .values({ cursor: signal.cursor, ...receipt })
        .onConflictDoUpdate({ target: sessionSignal.cursor, set: receipt });
      if (!reason) {
        hops = Math.max(hops, signal.hops + 1);
        events.push({
          cursor: signal.cursor,
          kind: signal.kind,
          sender,
          task: signal.taskId,
          request: signal.requestId,
          message: signal.message,
        });
      }
    }
    if (hops)
      await ctx.db
        .update(harnessSession)
        .set({ hops })
        .where(eq(harnessSession.id, session));
    return { id: batches.get(null) ?? null, events, known: true, enabled };
  },
});

const receipt = defineOp({
  name: "session.receipt",
  summary: "Record delivery status.",
  kind: "write",
  mcp: "code-only",
  input: z.strictObject({
    batch: recordId,
    status: z.enum(["delivered", "failed"]),
    reason: z.string().max(4096).optional(),
  }),
  async handler(ctx, { batch, status, reason }) {
    if (!ctx.connectionId || ctx.actor.kind !== "agent")
      forbidden("An agent connection is required.");
    const own = ctx.db
      .select({ id: harnessSession.id })
      .from(harnessSession)
      .where(eq(harnessSession.connectionId, ctx.connectionId));
    await ctx.db
      .update(sessionSignal)
      .set({ status, reason: reason ?? null })
      .where(
        and(
          eq(sessionSignal.batch, batch),
          eq(sessionSignal.status, "claimed"),
          inArray(sessionSignal.sessionId, own),
        ),
      );
    const [logged] = await ctx.db
      .update(sessionWake)
      .set({ status, reason: reason ?? null })
      .where(
        and(
          eq(sessionWake.id, batch),
          eq(sessionWake.status, "claimed"),
          inArray(sessionWake.sessionId, own),
        ),
      )
      .returning({ mode: sessionWake.mode });
    const owner = ctx.actor.ownerId;
    if (
      logged?.mode === "runner" &&
      status === "delivered" &&
      reason &&
      owner
    ) {
      const signals = await ctx.db
        .select({ request: agentSignal.requestId, task: agentSignal.taskId })
        .from(sessionSignal)
        .innerJoin(agentSignal, eq(agentSignal.cursor, sessionSignal.cursor))
        .where(eq(sessionSignal.batch, batch));
      const subjects = new Map<string, "task" | "request">();
      for (const signal of signals) {
        if (signal.task) subjects.set(signal.task, "task");
        if (signal.request) subjects.set(signal.request, "request");
      }
      // A receipt is history for the agent and its owner. Creating a comment here would wake more agents.
      if (subjects.size)
        await ctx.db.insert(event).values(
          [...subjects].map(([entityId, entity]) => ({
            actorId: ctx.actor.id,
            via: ctx.via,
            op: "session.receipt",
            at: ctx.now.toISOString(),
            entity,
            entityId,
            changes: [],
            summary:
              "The agent continued in the background. Find the local output path in its Agents wake log.",
            audience: [ctx.actor.id, owner],
          })),
        );
    }
    return { status };
  },
});

export const deliveryOps = [receiveSessionSignals, receipt] as const;
