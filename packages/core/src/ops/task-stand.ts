import { and, eq } from "drizzle-orm";
import { z } from "zod";
import { agentRun } from "../db/schema.ts";
import { forbidden, validation } from "../errors.ts";
import { defineOp, type OpContext } from "./define.ts";
import { getTask, stamp, type Task, taskRef } from "./fields.ts";
import { requestLine, requestText } from "./request-text.ts";

const stand = z.strictObject({
  id: taskRef,
  goal: requestLine(120, "What should be true when this task is done?"),
  done: requestLine(120, "What changed or was verified?"),
  next: requestLine(120, "The next concrete step."),
  where: requestLine(
    120,
    "Where to pick up: branch, commit, path or task history.",
  ),
  open: requestLine(
    120,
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
    const lines = Object.values(notes);
    if (lines.join("").length > 450)
      validation(
        "Keep the five Stand fields within 450 characters total. Point to existing evidence or history.",
      );
    for (const note of lines) requestText(note);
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
    const first =
      task.assigneeId === ctx.actor.id &&
      (task.stand
        ? task.stand.by !== ctx.actor.id || !task.stand.current
        : task.creatorId !== ctx.actor.id);
    const takenFrom = first
      ? (task.stand?.by ?? task.creatorId)
      : task.stand?.takenFrom;
    const takenOverAt = first
      ? stamp(ctx)
      : task.stand?.by === ctx.actor.id
        ? task.stand.takenOverAt
        : undefined;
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
      "Update task.stand before handing off or finishing: goal, done, next, where, and open.",
    );
}

export function inheritedStand(task: Task) {
  return task.stand?.current
    ? { ...task.stand, current: false, runId: null }
    : task.stand;
}
