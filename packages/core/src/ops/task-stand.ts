import { and, eq } from "drizzle-orm";
import { z } from "zod";
import { agentRun } from "../db/schema.ts";
import { forbidden, validation } from "../errors.ts";
import { fieldLimits } from "../text-limits.ts";
import { defineOp, type OpContext } from "./define.ts";
import { getTask, stamp, type Task, taskRef } from "./fields.ts";
import { requestLine, requestText } from "./request-text.ts";

const stand = z.strictObject({
  id: taskRef,
  goal: requestLine(
    fieldLimits.standLine,
    "What should be true when this task is done?",
  ),
  done: requestLine(fieldLimits.standLine, "What changed or was verified?"),
  next: requestLine(fieldLimits.standLine, "The next concrete step."),
  where: requestLine(
    fieldLimits.standLine,
    "Where to pick up: branch, commit, path or task history.",
  ),
  open: requestLine(
    fieldLimits.standLine,
    "Open issues, if-then contingencies and what to leave untouched.",
  ),
});

export const taskStand = defineOp({
  name: "task.stand",
  kind: "write",
  summary:
    "Replace the task’s current handover. Prior versions stay in history.",
  positional: ["id"],
  input: stand,
  async handler(ctx, { id, ...notes }) {
    const task = await getTask(ctx, id);
    if (ctx.actor.kind === "agent" && task.assigneeId !== ctx.actor.id)
      forbidden("Only the assigned agent may update this task’s handover.");
    for (const note of Object.values(notes)) requestText(note);
    const [active] = await ctx.db
      .select({ id: agentRun.id })
      .from(agentRun)
      .where(
        and(
          eq(agentRun.taskId, task.id),
          eq(agentRun.agentId, ctx.actor.id),
          eq(agentRun.state, "running"),
        ),
      )
      .limit(1);
    const sender = task.assignedBy ?? task.creatorId;
    const first =
      task.assigneeId === ctx.actor.id &&
      sender !== ctx.actor.id &&
      !task.assignmentTakenAt;
    const takenFrom = first || task.assignmentTakenAt ? sender : undefined;
    const takenOverAt = first
      ? stamp(ctx)
      : (task.assignmentTakenAt ?? undefined);
    const value = {
      ...(takenOverAt ? { takenOverAt, takenFrom } : {}),
      ...notes,
      by: ctx.actor.id,
      at: stamp(ctx),
      current: true,
      runId: active?.id ?? null,
    };
    await ctx.audit.update("task", task, {
      stand: value,
      ...(first ? { assignmentTakenAt: takenOverAt } : {}),
      updatedAt: stamp(ctx),
    });
    return value;
  },
});

export function requireStand(ctx: OpContext, task: Task, runId?: string) {
  if (ctx.actor.kind !== "agent") return;
  if (
    !task.stand?.current ||
    task.stand.by !== ctx.actor.id ||
    (runId && task.stand.runId !== runId)
  )
    validation(
      "Update task.stand before handing off, blocking or leaving the task open: goal, done, next, where, and open.",
    );
}

export function inheritedStand(task: Task) {
  return task.stand?.current
    ? { ...task.stand, current: false, runId: null }
    : task.stand;
}
