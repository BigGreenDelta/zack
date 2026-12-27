import { t } from "@zack/i18n";
import { taskLabels } from "../task-keys.ts";
import type { RunContext } from "./define.ts";

// Only follow paths to task rows in the operation contract. In particular,
// never interpret a custom field, history snapshot or idea number as a task.
const paths = {
  "request.list": ["requests"],
  "request.wait": [""],
  "run.list": [""],
  "worker.assign": [""],
  "time.audit": ["findings"],
  "task.get": ["links", ""],
  "task.create": ["similar", ""],
  "run.acknowledge": [""],
  "source.voice": [""],
  "todo.plan": [""],
  "doc.get": ["playbookTasks"],
  "doc.playbook": ["run.tasks"],
  "doc.import_list": ["tasks"],
  prime: [
    "tasks",
    "requests",
    "handoffs",
    "pulse.unblocked",
    "pulse.completedByPeople",
    "pulse.completedByAgents",
  ],
  search: ["tasks", "actors.openTasks"],
  "worker.queue": ["tasks", "waiting"],
  "meeting.get": ["tasks", "mentioned", "followUps.tasks"],
  "asset.get": ["openTasks"],
  "idea.get": ["tasks", "experiments.tasks"],
  "idea.promote": ["task"],
  "experiment.create": ["tasks"],
  "experiment.start": ["tasks"],
  "time.start": ["entry.task", "stopped.task"],
  "time.status": ["entry.task"],
  "time.resolve_runaway": ["entry.task"],
  "time.active": ["task"],
  "time.add": ["task"],
  "time.stop": ["task"],
  "time.update": ["task"],
  "time.split": ["first.task", "second.task"],
  "time.list": ["entries.task"],
  "time.bulk_update": ["entries.task"],
  "time.phrase": ["task", "choices.task"],
  "time.copy_week": ["rows.task"],
  "time.week": ["rows.task"],
  "time.invoice_draft": ["claim.task"],
  "time.invoice_handoff": ["claim"],
  "time.favourites": ["favourites.task", "recents.task"],
  "time.suggest_day": ["suggestions.task"],
  "time.report": ["agentRuns.byTask.task"],
  "time.overview": ["people.currentTimer.task"],
} as const;

type Paths<N> = N extends keyof typeof paths
  ? (typeof paths)[N][number]
  : N extends `task.${string}`
    ? ""
    : never;
type Child<P, K> = K extends string
  ? P extends K
    ? ""
    : P extends `${K}.${infer R}`
      ? R
      : never
  : never;
type References<T> = (T extends { num: number } ? { key?: string } : unknown) &
  (T extends { task: number | null } ? { taskKey?: string } : unknown) &
  (T extends { from: number; to: number }
    ? { fromKey?: string; toKey?: string }
    : unknown) &
  ("blockedBy" extends keyof T ? { blockedByKeys?: string[] } : unknown) &
  (T extends { tasks: number[] } ? { taskKeys?: string[] } : unknown);
type Reply<T, P> = [P] extends [never]
  ? T
  : T extends readonly (infer U)[]
    ? Reply<U, P>[]
    : T extends object
      ? { [K in keyof T]: Reply<T[K], Child<P, K>> } & ("" extends P
          ? References<T>
          : unknown)
      : T;

/** One query for the entire reply. Copy just the changed branches: some
 * objects are also used by the audit, where only the stable number belongs. */
export function taskReplies<N extends string, I, O>(
  name: N,
  handler: (ctx: RunContext, input: I) => Promise<O>,
) {
  const fields: readonly string[] | undefined =
    paths[name as keyof typeof paths] ??
    (name.startsWith("task.") ? [""] : undefined);
  return async (ctx: RunContext, input: I): Promise<Reply<O, Paths<N>>> => {
    const result = await handler(ctx, input);
    if (!fields) return result as Reply<O, Paths<N>>;
    const numbers: number[] = [];
    const updates: ((key: (num: number) => string) => void)[] = [];
    function visit(value: unknown, path: string[]): unknown {
      if (!value || typeof value !== "object") return value;
      if (Array.isArray(value)) return value.map((item) => visit(item, path));
      const row = value as Record<string, unknown>;
      if (path.length) {
        const [field, ...rest] = path;
        return row[field] == null
          ? row
          : { ...row, [field]: visit(row[field], rest) };
      }
      const copy = { ...row };
      const add = (field: string, target: string) => {
        const num = row[field];
        if (typeof num !== "number") return;
        numbers.push(num);
        updates.push((key) => {
          const ref = key(num);
          if (field === "num" || ref !== `Z-${num}`) copy[target] = ref;
          if (field === "num" && row.stand && ref !== `Z-${num}`) {
            const stand = row.stand as { goal?: string };
            for (const language of ["en", "de"] as const) {
              const goal = t(language, "serverErrors.runStandGoal", { num });
              if (stand.goal === goal)
                copy.stand = { ...stand, goal: goal.replace(`Z-${num}`, ref) };
            }
          }
        });
      };
      add("num", "key");
      add("task", "taskKey");
      if (name === "task.links" || name === "task.get") {
        add("from", "fromKey");
        add("to", "toKey");
      }
      const audit = name === "time.audit";
      const refs = audit ? row.tasks : row.blockedBy;
      if (Array.isArray(refs) && refs.every((num) => typeof num === "number")) {
        numbers.push(...refs);
        updates.push((key) => {
          if (refs.some((num) => key(num) !== `Z-${num}`))
            copy[audit ? "taskKeys" : "blockedByKeys"] = refs.map(key);
        });
      }
      return copy;
    }
    let output: unknown = result;
    for (const path of fields)
      output = visit(output, path ? path.split(".") : []);
    const key = await taskLabels(ctx.db, numbers);
    for (const update of updates) update(key);
    return output as Reply<O, Paths<N>>;
  };
}
