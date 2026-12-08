import { z } from "zod";
import { conflict } from "../errors.ts";
import { defineOp } from "./define.ts";
import {
  clearTaskInbox,
  date,
  daysAfter,
  getTask,
  stamp,
  taskRef,
} from "./fields.ts";

/** Plans a task on a day (status todo, keeping doing) or clears the day (backlog). */
const plan = defineOp({
  name: "todo.plan",
  summary: "Plan a task on a day; on null clears the day.",
  kind: "write",
  positional: ["id", "on"],
  input: z.strictObject({
    id: taskRef,
    on: date.nullable().describe("Day, or null for no day."),
  }),
  async handler(ctx, { id, on }) {
    const task = await getTask(ctx, id);
    if (["done", "trash", "draft"].includes(task.status))
      conflict(`Z-${task.num} is ${task.status}; reopen it first.`);
    const holder =
      ctx.actor.kind === "agent" && ctx.actor.ownerId
        ? ctx.actor.ownerId
        : ctx.actor.id;
    const changed = await ctx.audit.update("task", task, {
      status: on ? (task.status === "doing" ? "doing" : "todo") : "backlog",
      plannedOn: on,
      expiresAt: on
        ? null
        : task.dueOn
          ? null
          : daysAfter(ctx.now, 7).toISOString(),
      assigneeId: task.assigneeId ?? holder,
      updatedAt: stamp(ctx),
    });
    await clearTaskInbox(ctx, task, "expiry", "rescheduled");
    return changed;
  },
});

export const planOps = [plan] as const;
