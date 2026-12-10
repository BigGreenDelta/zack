import type { ChainStep } from "./actions";
import type { TaskCard } from "./model";

export class BatchRefusal extends Error {}
type PlanState = Pick<TaskCard, "status" | "assignee" | "plannedOn"> &
  Partial<Pick<TaskCard, "dueOn" | "expiresAt">>;
export type TaskJob = {
  num: number;
  task?: PlanState;
  step: () => ChainStep | null;
};

export async function applyBatch(
  jobs: readonly TaskJob[],
  send: (op: ChainStep) => Promise<{ events: string[] }>,
) {
  const events: string[] = [];
  const changed: number[] = [];
  const failures: { num: number; error: unknown }[] = [];
  for (const { num, task, step } of jobs) {
    try {
      const op = step();
      if (op?.name === "todo.plan" && task && samePlan(task, op.input.on))
        continue;
      const receipt = op && (await send(op));
      if (receipt?.events.length) {
        changed.push(num);
        events.push(...receipt.events);
      }
    } catch (error) {
      failures.push({ num, error });
    }
  }
  return { changed, failures, events };
}

function samePlan(t: PlanState, day: string | null) {
  return (
    t.plannedOn === day &&
    !t.expiresAt &&
    (day
      ? !!t.assignee && (t.status === "todo" || t.status === "doing")
      : t.status === "backlog" && !!t.dueOn)
  );
}
