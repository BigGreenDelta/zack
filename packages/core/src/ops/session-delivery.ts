import { randomUUID } from "node:crypto";
import {
  and,
  asc,
  count,
  desc,
  eq,
  exists,
  getTableColumns,
  gt,
  gte,
  inArray,
  isNull,
  lte,
  ne,
  notExists,
  or,
  sql,
} from "drizzle-orm";
import { z } from "zod";
import { managedSignalMachine } from "../agent-signals.ts";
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
import { currentMachine } from "./agent-machines.ts";
import { defineOp } from "./define.ts";
import { getTask, recordId, taskRef } from "./fields.ts";
import { activeRecipient, readableSignals } from "./recipients.ts";
import { closedQuestionUpdate, keyBatchRef } from "./request-access.ts";
import { visibleSessions } from "./sessions.ts";

const claimCutoff = (now: Date) => new Date(+now - 3_600_000).toISOString();

export const receiveSessionSignals = defineOp({
  name: "session.receive",
  summary: "Claim addressed updates.",
  kind: "write",
  mcp: "code-only",
  input: z.strictObject({
    session: recordId.optional(),
    focus: z
      .enum(["outcome", "follow-up", "task-answer", "task-end"])
      .optional(),
    request: recordId.optional(),
    task: taskRef.optional(),
    cursors: z.array(z.number().int().positive()).max(500).optional(),
    mode: z.enum(["start", "stop", "runner", "wait"]),
  }),
  async handler(
    ctx,
    { session: registered, mode, cursors, request, task, focus },
  ) {
    if (!ctx.connectionId || ctx.actor.kind !== "agent")
      forbidden("An agent connection is required.");
    const sessions = await visibleSessions(ctx);
    // A standalone CLI listener has no harness identity. Its reservation is
    // owned by its authenticated connection just like a registered session's.
    const listener = !registered && mode === "wait";
    const [standalone] = listener
      ? await ctx.db
          .insert(harnessSession)
          .values({
            connectionId: ctx.connectionId,
            harness: "listener",
            session: "cli-wait",
            machine: "",
            lastSeen: ctx.now.toISOString(),
            state: "ended",
          })
          .onConflictDoUpdate({
            target: [
              harnessSession.connectionId,
              harnessSession.harness,
              harnessSession.session,
            ],
            set: { lastSeen: ctx.now.toISOString() },
          })
          .returning()
      : [];
    const target = found(
      standalone ??
        sessions.find(
          (row) =>
            row.id === registered && row.connectionId === ctx.connectionId,
        ),
      "Session",
    );
    const session = target.id;
    const machine = listener ? await currentMachine(ctx) : target.machine;
    const start = mode === "start";
    const [connection] = await ctx.db
      .select()
      .from(agentConnection)
      .where(eq(agentConnection.id, target.connectionId));
    const enabled = ctx.actor.wakeEnabled && connection.wakeEnabled;
    if (start) {
      // Some daemon-owned hooks inherit no environment from the sender.
      // A runner handoff arriving concurrently with SessionStart is automatic.
      const [inFlight] = await ctx.db
        .select({ id: sessionWake.id })
        .from(sessionWake)
        .where(
          and(
            eq(sessionWake.sessionId, session),
            inArray(sessionWake.mode, ["runner", "wait"]),
            inArray(sessionWake.status, [
              "claimed",
              "handed",
              "queueing",
              "queued",
            ]),
            gt(sessionWake.at, new Date(+ctx.now - 60000).toISOString()),
          ),
        )
        .limit(1);
      if (inFlight) return { id: null, events: [], known: true, enabled };
    }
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
    if (!(await activeRecipient(ctx.db, ctx.actor.id)))
      return { id: null, events: [], known: false, enabled: false };
    const match = and(
      or(
        sql`${agentSignal.connectionId} is not null`,
        isNull(agentSignal.machine),
        machine ? eq(agentSignal.machine, machine) : undefined,
      ),
      mode !== "wait" ? gt(agentSignal.cursor, ctx.actor.wakeAfter) : undefined,
      notExists(
        ctx.db
          .select({ id: agentRun.id })
          .from(agentRun)
          .where(
            and(
              eq(agentRun.agentId, ctx.actor.id),
              eq(agentRun.taskId, agentSignal.taskId),
              managedSignalMachine(ctx.db, agentRun.workerId),
              eq(agentSignal.kind, "task"),
              gt(agentSignal.cursor, agentRun.listenAfter),
              isNull(agentRun.endedAt),
            ),
          ),
      ),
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
              inArray(agentSignal.kind, ["request_follow_up", "outcome"]),
              managedSignalMachine(ctx.db, agentRun.workerId),
              isNull(agentRun.endedAt),
              eq(agentRun.agentId, ctx.actor.id),
            ),
          ),
      ),
      eq(agentSignal.agentId, ctx.actor.id),
      request
        ? or(
            eq(agentSignal.requestId, request),
            inArray(
              agentSignal.requestId,
              ctx.db
                .select({ id: requestRow.id })
                .from(requestRow)
                .where(eq(keyBatchRef, request)),
            ),
          )
        : undefined,
      focus === "outcome"
        ? eq(agentSignal.kind, "outcome")
        : focus === "follow-up"
          ? eq(agentSignal.kind, "request_follow_up")
          : focus === "task-answer"
            ? sql`${agentSignal.kind}='task' and ${agentSignal.message} like 'task.answer ·%'`
            : focus === "task-end"
              ? sql`${agentSignal.kind}='task' and (${agentSignal.message} like '%"status":"done"%' or ${agentSignal.message} like '%"status":"trash"%')`
              : undefined,
      taskId ? eq(agentSignal.taskId, taskId) : undefined,
      cursors ? inArray(agentSignal.cursor, cursors) : undefined,
    );
    // Several historical outcomes may exist (fallback, later answer). A focused
    // wait represents only the latest outcome, even when it was already claimed.
    const focusedRows =
      request && focus === "outcome"
        ? await readableSignals(
            ctx,
            await ctx.db
              .select()
              .from(agentSignal)
              .where(match)
              .orderBy(desc(agentSignal.cursor)),
          )
        : undefined;
    if (focusedRows && !focusedRows.length)
      return { id: null, events: [], known: false, enabled };
    const candidates = await ctx.db
      .select({
        ...getTableColumns(agentSignal),
        closed: closedQuestionUpdate(ctx.now),
        previous: sessionSignal.status,
        previousBatch: sessionSignal.batch,
        keyBatch: keyBatchRef,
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
      .leftJoin(requestRow, eq(requestRow.id, agentSignal.requestId))
      .leftJoin(sessionSignal, eq(sessionSignal.cursor, agentSignal.cursor))
      .where(
        and(
          match,
          focusedRows
            ? eq(agentSignal.cursor, focusedRows[0].cursor)
            : undefined,
          or(
            isNull(sessionSignal.cursor),
            start
              ? inArray(sessionSignal.status, [
                  "deferred",
                  "failed",
                  "uncertain",
                ])
              : undefined,
            and(
              inArray(
                sessionSignal.status,
                start ? ["claimed", "handed"] : ["claimed"],
              ),
              lte(sessionSignal.at, claimCutoff(ctx.now)),
            ),
          ),
        ),
      )
      .orderBy(
        sql`case when ${sessionSignal.cursor} is null then 0 else 1 end`,
        asc(sessionSignal.at),
        asc(agentSignal.cursor),
      );
    const pending = await readableSignals(ctx, candidates);
    if (!pending.length) {
      const known =
        (request || taskId) &&
        (
          focusedRows ??
          (await readableSignals(
            ctx,
            await ctx.db.select().from(agentSignal).where(match),
          ))
        ).length;
      return { id: null, events: [], known: !!known, enabled };
    }
    const bindings = await ctx.db
      .select({
        subject: sessionSubject.subject,
        machine: harnessSession.machine,
        connectionId: harnessSession.connectionId,
        sessionId: sessionSubject.sessionId,
        state: harnessSession.state,
      })
      .from(sessionSubject)
      .innerJoin(
        harnessSession,
        eq(harnessSession.id, sessionSubject.sessionId),
      )
      .where(eq(sessionSubject.agentId, ctx.actor.id));
    const map = new Map(bindings.map((row) => [row.subject, row]));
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
          inArray(sessionWake.status, [
            "recovered",
            "claimed",
            "handed",
            "failed",
            "delivered",
            "uncertain",
            "queueing",
            "queued",
          ]),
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
          inArray(sessionWake.status, [
            "recovered",
            "claimed",
            "handed",
            "failed",
            "delivered",
            "uncertain",
            "queueing",
            "queued",
          ]),
        ),
      )
      .limit(1);
    const events = [];
    const batches = new Map<string | null, string>();
    let bytes = 2;
    let reservations = 0;
    const recovered = new Set<string>();
    for (const {
      sender,
      previous,
      previousBatch,
      closed,
      keyBatch,
      ...signal
    } of pending) {
      const binding =
        map.get(signal.requestId ?? "") ??
        map.get(keyBatch) ??
        map.get(signal.taskId ?? "");
      const bound = signal.connectionId
        ? binding?.connectionId === signal.connectionId
          ? binding
          : undefined
        : !signal.machine || binding?.machine === signal.machine
          ? binding
          : undefined;
      if (target.state === "replacing" || bound?.state === "replacing")
        continue;
      const origin = sessions.find((row) => row.id === bound?.sessionId);
      if (listener) {
        if (origin && origin.connectionId !== ctx.connectionId) continue;
      } else {
        const idle =
          signal.connectionId || signal.machine
            ? sessions.find(
                (row) =>
                  row.state === "idle" &&
                  (signal.connectionId
                    ? row.connectionId === signal.connectionId
                    : row.machine === signal.machine),
              )
            : fallback;
        if (
          (origin ?? idle ?? (mode !== "runner" ? target : undefined))?.id !==
          session
        )
          continue;
      }
      if (mode === "runner" && target.state === "busy") continue;
      const reason = closed
        ? "Question closed"
        : start
          ? null
          : !enabled
            ? "Waking disabled"
            : daily.n >= 20
              ? "Daily wake limit"
              : recent
                ? "Session wake limit"
                : null;
      const status = closed ? "closed" : reason ? "deferred" : "claimed";
      const item = {
        at: signal.at,
        cursor: signal.cursor,
        kind: signal.kind,
        hop: signal.hop,
        sender,
        task: signal.taskId,
        request: signal.requestId,
        message:
          signal.message.length > 1800
            ? signal.message.slice(0, 1800) + "…"
            : signal.message,
        possiblySeen:
          previous === "claimed" ||
          previous === "uncertain" ||
          previous === "handed",
      };
      const size = Buffer.byteLength(JSON.stringify(item)) + 1;
      if (reservations >= 16 || bytes + size > 16384) break;
      reservations++;
      if (
        previousBatch &&
        previous &&
        ["claimed", "handed", "uncertain"].includes(previous)
      )
        recovered.add(previousBatch);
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
          status,
          reason,
        });
      }
      const receipt = {
        sessionId: session,
        batch: id,
        at: ctx.now.toISOString(),
        status,
        reason,
      };
      await ctx.db
        .insert(sessionSignal)
        .values({ cursor: signal.cursor, ...receipt })
        .onConflictDoUpdate({ target: sessionSignal.cursor, set: receipt });
      if (!reason) {
        events.push(item);
        bytes += size;
      }
    }
    // A holder must never confirm or forward an old batch after even one of its cursors moved.
    if (recovered.size)
      await ctx.db
        .update(sessionWake)
        .set({ status: "recovered" })
        .where(inArray(sessionWake.id, [...recovered]));
    return { id: batches.get(null) ?? null, events, known: true, enabled };
  },
});

export const recordReceipt = defineOp({
  name: "session.receipt",
  summary: "Record delivery status.",
  kind: "write",
  mcp: "code-only",
  input: z.strictObject({
    batch: recordId,
    status: z.enum([
      "delivered",
      "failed",
      "uncertain",
      "queueing",
      "queued",
      "handed",
    ]),
    reason: z.string().max(4096).optional(),
  }),
  async handler(ctx, { batch, status, reason }) {
    if (!ctx.connectionId || ctx.actor.kind !== "agent")
      forbidden("An agent connection is required.");
    const own = ctx.db
      .select({ id: harnessSession.id })
      .from(harnessSession)
      .where(eq(harnessSession.connectionId, ctx.connectionId));
    const from = {
      handed: ["claimed"],
      queueing: ["claimed"],
      queued: ["queueing", "queued"],
      delivered: ["claimed", "handed", "queueing", "queued", "uncertain"],
      failed: ["claimed", "handed", "queueing"],
      uncertain: ["claimed", "handed"],
    }[status];
    if (status === "handed" || status === "queueing") {
      const rows = await ctx.db
        .select({
          ...getTableColumns(agentSignal),
          closed: closedQuestionUpdate(ctx.now),
        })
        .from(sessionSignal)
        .innerJoin(agentSignal, eq(agentSignal.cursor, sessionSignal.cursor))
        .where(
          and(
            eq(sessionSignal.batch, batch),
            eq(sessionSignal.status, "claimed"),
            inArray(sessionSignal.sessionId, own),
          ),
        );
      if (
        rows.some((row) => row.closed) ||
        (await readableSignals(ctx, rows)).length !== rows.length
      ) {
        // No handoff yet. Release the entire batch so its remaining visible cursors can be routed afresh.
        await ctx.db
          .update(sessionWake)
          .set({ status: "recovered" })
          .where(
            and(eq(sessionWake.id, batch), eq(sessionWake.status, "claimed")),
          );
        await ctx.db
          .delete(sessionSignal)
          .where(
            and(
              eq(sessionSignal.batch, batch),
              eq(sessionSignal.status, "claimed"),
              inArray(sessionSignal.sessionId, own),
            ),
          );
        return { status, accepted: false };
      }
    }
    const [logged] = await ctx.db
      .update(sessionWake)
      .set({ status, reason: reason ?? null })
      .where(
        and(
          eq(sessionWake.id, batch),
          inArray(sessionWake.status, from),
          inArray(sessionWake.sessionId, own),
          or(
            ne(sessionWake.status, "claimed"),
            gt(sessionWake.at, claimCutoff(ctx.now)),
          ),
          exists(
            ctx.db
              .select({ cursor: sessionSignal.cursor })
              .from(sessionSignal)
              .where(
                and(
                  eq(sessionSignal.batch, batch),
                  inArray(sessionSignal.status, from),
                ),
              ),
          ),
        ),
      )
      .returning({ mode: sessionWake.mode });
    if (!logged) return { status, accepted: false };
    await ctx.db
      .update(sessionSignal)
      .set({ status, reason: reason ?? null })
      .where(
        and(
          eq(sessionSignal.batch, batch),
          inArray(sessionSignal.status, from),
          inArray(sessionSignal.sessionId, own),
        ),
      );
    const owner = ctx.actor.ownerId;
    if (
      logged?.mode === "runner" &&
      status === "delivered" &&
      reason &&
      owner
    ) {
      const signals = await ctx.db
        .select(getTableColumns(agentSignal))
        .from(sessionSignal)
        .innerJoin(agentSignal, eq(agentSignal.cursor, sessionSignal.cursor))
        .where(eq(sessionSignal.batch, batch));
      const subjects = new Map<string, "task" | "request">();
      for (const signal of await readableSignals(ctx, signals)) {
        if (signal.taskId) subjects.set(signal.taskId, "task");
        if (signal.requestId) subjects.set(signal.requestId, "request");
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
    return { status, accepted: true };
  },
});

export const deliveryOps = [receiveSessionSignals, recordReceipt] as const;
