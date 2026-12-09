import {
  and,
  asc,
  desc,
  eq,
  gt,
  isNotNull,
  isNull,
  or,
  sql,
} from "drizzle-orm";
import { isAreaOn } from "./areas.ts";
import type { Db } from "./db/index.ts";
import {
  actor,
  agentRun,
  agentSignal,
  type event,
  request,
  task,
} from "./db/schema.ts";

import { keyRequesterStatus } from "./ops/key-reviews.ts";
import { keyBatchRef, keyReviewBatch } from "./ops/request-access.ts";
import { wakeText } from "./ops/request-text.ts";

export function outcomeData(
  row: Pick<
    typeof request.$inferSelect,
    | "answer"
    | "answerText"
    | "question"
    | "selections"
    | "evidence"
    | "verdict"
    | "fallbackAt"
    | "decision"
    | "handoff"
    | "secretRef"
  >,
) {
  return {
    withdrawn: row.question.withdrawal,
    answer:
      row.selections ??
      row.answer ??
      (row.fallbackAt ? row.question.fallback : null),
    answerText: row.answerText ?? undefined,
    evidence: row.evidence,
    verdict: row.verdict,
    decision: row.decision,
    returned: row.handoff?.returnedAt ? row.question.blocker : undefined,
    privateDelivery: !!row.secretRef,
  };
}

export async function latestSignal(db: Db, agentId: string) {
  const [last] = await db
    .select({ cursor: agentSignal.cursor })
    .from(agentSignal)
    .where(eq(agentSignal.agentId, agentId))
    .orderBy(desc(agentSignal.cursor))
    .limit(1);
  return last?.cursor ?? 0;
}

export function unreadRequestFollowUps(
  db: Db,
  agentId: string,
  requestId: string,
  since: number,
) {
  return db
    .select({
      cursor: agentSignal.cursor,
      actorId: agentSignal.actorId,
      question: agentSignal.message,
    })
    .from(agentSignal)
    .where(
      and(
        eq(agentSignal.agentId, agentId),
        eq(agentSignal.requestId, requestId),
        eq(agentSignal.kind, "request_follow_up"),
        gt(agentSignal.cursor, since),
      ),
    )
    .orderBy(asc(agentSignal.cursor));
}

export async function wakeTaskSession(
  db: Db,
  run: typeof agentRun.$inferSelect,
  now: Date,
  options: { followUpsOnly?: boolean } = {},
) {
  if (
    !run.workerId ||
    run.state !== "needs_input" ||
    run.listenAfter == null ||
    run.resumeAnswer ||
    run.cancelRequestedAt ||
    run.endedAt
  )
    return;
  const [signal] = await db
    .select({
      message: agentSignal.message,
      actorId: agentSignal.actorId,
      cursor: agentSignal.cursor,
      kind: agentSignal.kind,
      requestId: agentSignal.requestId,
      request,
    })
    .from(agentSignal)
    .leftJoin(request, eq(request.id, agentSignal.requestId))
    .where(
      and(
        eq(agentSignal.agentId, run.agentId),
        eq(agentSignal.taskId, run.taskId),
        gt(agentSignal.cursor, run.listenAfter),
        or(
          and(
            eq(agentSignal.kind, "request_follow_up"),
            eq(request.runId, run.id),
            run.waitingRequestId
              ? eq(request.id, run.waitingRequestId)
              : undefined,
          ),
          options.followUpsOnly || run.waitingRequestId
            ? undefined
            : eq(agentSignal.kind, "task"),
          options.followUpsOnly
            ? undefined
            : and(
                eq(agentSignal.kind, "outcome"),
                eq(request.runId, run.id),
                isNull(request.wokeAt),
                run.waitingRequestId
                  ? or(
                      eq(request.id, run.waitingRequestId),
                      eq(keyBatchRef, run.waitingRequestId),
                    )
                  : undefined,
                or(
                  isNotNull(request.stoppedAt),
                  isNotNull(request.answeredAt),
                  isNotNull(request.fallbackAt),
                  and(
                    isNull(request.targetId),
                    sql`${request.handoff}->>'returnedAt' is not null`,
                  ),
                ),
              ),
        ),
      ),
    )
    .orderBy(
      desc(sql`${agentSignal.kind} = 'request_follow_up'`),
      asc(
        sql`case when ${agentSignal.kind} = 'request_follow_up' then ${agentSignal.cursor} end`,
      ),
      desc(agentSignal.cursor),
    )
    .limit(1);
  if (signal) {
    const batch = keyReviewBatch(signal.request?.approval);
    if (batch && !(await isAreaOn(db, "keys"))) return;
    const keys = batch
      ? await keyRequesterStatus(db, batch, run.agentId, now)
      : null;
    if (batch && (!keys || keys.pending.length)) return;
    const outcome =
      signal.kind === "request_follow_up"
        ? `The person sent a follow-up on request ${signal.requestId}. Read request.wait for its current state. ${JSON.stringify({ actorId: signal.actorId, text: signal.message })}`
        : (keys?.summary ??
          `${signal.message} ${signal.request && signal.request.requesterId === run.agentId ? JSON.stringify(outcomeData(signal.request)) : ""}`);
    await db
      .update(agentRun)
      .set({
        // A follow-up wakes the session without acknowledging a request outcome.
        waitingRequestId:
          signal.kind === "request_follow_up"
            ? null
            : (run.waitingRequestId ?? batch ?? signal.requestId),
        resumeSignalCursor: signal.cursor,
        resumeAnswer: wakeText(
          `Task update (reference data): ${batch ? `Key request ${batch}. ` : ""}${outcome}. Read the current task before continuing.`,
        ),
      })
      .where(and(eq(agentRun.id, run.id), isNull(agentRun.resumeAnswer)));
    return true;
  }
}

/** Project addressed facts inside the audit transaction, while the assignee is known. */
export async function addressAgentChanges(
  db: Db,
  entry: typeof event.$inferSelect,
) {
  const relevant = entry.changes.filter(
    (c) => ["request", "task", "comment"].includes(c.entity) && c.after,
  );
  if (!relevant.length) return;
  const sender =
    entry.actorId &&
    (await db.query.actor.findFirst({
      where: eq(actor.id, entry.actorId),
      columns: { kind: true },
    }));
  const signals = new Map<string, typeof agentSignal.$inferInsert>();
  function add(
    agentId: unknown,
    taskId: unknown,
    requestId: string | null,
    kind: string,
    message: string,
    batchKey?: string,
  ) {
    if (
      typeof agentId !== "string" ||
      (agentId === entry.actorId && kind !== "outcome")
    )
      return;
    const signal = {
      agentId,
      taskId: typeof taskId === "string" ? taskId : null,
      requestId,
      kind,
      message: wakeText(message),
    };
    signals.set(batchKey ?? JSON.stringify(signal), signal);
  }
  for (const change of relevant) {
    const row = change.after;
    if (!row) continue;
    const before = change.before;
    if (change.entity === "request") {
      const withdrawn = row.stoppedAt && !before?.stoppedAt && !row.answeredAt;
      if (
        withdrawn &&
        before?.targetId &&
        ["once", "standing", "preset"].includes(String(before.decision))
      )
        add(
          before.targetId,
          null,
          change.id,
          "withdrawn",
          "Handoff withdrawn. No work is needed.",
        );
      if (
        (row.answeredAt !== before?.answeredAt && row.answeredAt) ||
        (row.fallbackAt !== before?.fallbackAt && row.fallbackAt) ||
        (row.stoppedAt !== before?.stoppedAt && row.stoppedAt) ||
        entry.op === "request.return"
      ) {
        const batch = keyReviewBatch(row.approval);
        if (batch && typeof row.requesterId === "string") {
          const keys = await keyRequesterStatus(
            db,
            batch,
            row.requesterId,
            new Date(entry.at),
          );
          if (keys && !keys.pending.length) {
            const [sent] = await db
              .select({ cursor: agentSignal.cursor })
              .from(agentSignal)
              .innerJoin(request, eq(request.id, agentSignal.requestId))
              .where(
                and(
                  eq(agentSignal.agentId, row.requesterId),
                  eq(agentSignal.kind, "outcome"),
                  eq(keyBatchRef, batch),
                  sql`${agentSignal.message} like 'Key request %'`,
                ),
              )
              .limit(1);
            if (!sent)
              add(
                row.requesterId,
                row.taskId,
                change.id,
                "outcome",
                `Key request ${batch} decided · read request.wait`,
                batch,
              );
          }
        } else {
          add(
            row.requesterId,
            row.taskId,
            change.id,
            "outcome",
            withdrawn
              ? "Request withdrawn · read request.wait"
              : entry.op === "request.return"
                ? `Returned: ${row.answer}`
                : `${entry.op} · read request.wait`,
          );
        }
      }
      if (
        row.targetId &&
        ["once", "standing", "preset"].includes(String(row.decision)) &&
        (before?.targetId !== row.targetId || before?.decision !== row.decision)
      )
        add(
          row.targetId,
          row.taskId,
          change.id,
          "handoff",
          "Handoff released · read request.list",
        );
    } else if (change.entity === "task") {
      if (row.assignmentTakenAt && !before?.assignmentTakenAt)
        add(
          row.assignedBy ?? row.creatorId,
          change.id,
          null,
          "takeover",
          `Task ${row.num} taken over by ${entry.actorId} · read task.get`,
        );
      if (row.assigneeId !== before?.assigneeId && row.assigneeId)
        add(
          row.assigneeId,
          change.id,
          null,
          "assignment",
          "Assigned · read task.get and the Stand",
        );
      if (
        sender &&
        sender.kind === "human" &&
        entry.op !== "task.decline" &&
        before &&
        ["assigneeId", "status", "blocker", "answer", "selections"].some(
          (field) =>
            JSON.stringify(before[field]) !== JSON.stringify(row[field]),
        )
      ) {
        const message = `${entry.op} · ${JSON.stringify({ status: row.status, blocker: row.blocker, answer: row.selections ?? row.answer, assigneeId: row.assigneeId })} · read task.get`;
        for (const recipient of [
          before.assigneeId,
          row.assigneeId,
          row.creatorId,
          row.askedBy,
        ])
          add(recipient, change.id, null, "task", message);
      }
    } else if (
      !before &&
      sender &&
      sender.kind === "human" &&
      typeof row.taskId === "string"
    ) {
      const linked = await db.query.task.findFirst({
        where: eq(task.id, row.taskId),
        columns: { assigneeId: true, creatorId: true },
      });
      if (entry.op === "task.decline") {
        const assignment = relevant.find(
          (c) => c.entity === "task" && c.id === row.taskId,
        );
        for (const recipient of [
          linked?.creatorId,
          assignment?.before?.assignedBy,
          assignment?.before?.askedBy,
        ])
          add(recipient, row.taskId, null, "task", String(row.body));
      }
      add(
        linked?.assigneeId,
        row.taskId,
        null,
        "task",
        `${entry.op} · ${String(row.body).slice(0, 500)} · read comment.list`,
      );
    }
  }
  for (const signal of signals.values()) {
    const agent = await db.query.actor.findFirst({
      where: and(eq(actor.id, signal.agentId), eq(actor.kind, "agent")),
      columns: { id: true },
    });
    if (!agent) continue;
    await db.insert(agentSignal).values(signal);
    if (
      (signal.kind === "task" || signal.kind === "outcome") &&
      signal.taskId
    ) {
      const run = await db.query.agentRun.findFirst({
        where: and(
          eq(agentRun.taskId, signal.taskId),
          eq(agentRun.agentId, signal.agentId),
          eq(agentRun.state, "needs_input"),
          isNull(agentRun.endedAt),
        ),
      });
      if (run) await wakeTaskSession(db, run, new Date(entry.at));
    }
  }
}
