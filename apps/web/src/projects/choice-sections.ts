import type { TaskField } from "../fields/data";
import type { Project, TaskCard } from "../tasks/model";
import type { DragTask } from "../tasks/task-drag";

type Section = {
  value: string | null;
  archived: boolean;
  total: number;
  done: number;
  tasks: TaskCard[];
};

const key = (value: string | null) => value?.toLowerCase() ?? "";

/** As in task.list, fields of one name may have different kinds in children. */
export function choiceSections(
  field: TaskField,
  fields: TaskField[],
  tasks: TaskCard[],
  progress: NonNullable<Project["grouping"]>["progress"],
) {
  const byProject = new Map(
    fields
      .filter(
        (item) =>
          item.kind === "choice" &&
          !item.archivedAt &&
          key(item.name) === key(field.name),
      )
      .map((item) => [item.project, item]),
  );
  const active = new Map(
    (field.choices ?? []).map((name) => [key(name), name]),
  );
  const sections = new Map<string, Section>();
  const section = (value: string | null) => {
    const id = key(value);
    let row = sections.get(id);
    if (!row) {
      row = {
        value,
        archived: !!value && !active.has(id),
        total: 0,
        done: 0,
        tasks: [],
      };
      sections.set(id, row);
    }
    return row;
  };
  for (const name of active.values()) section(name);
  for (const { choice, done, total } of progress) {
    const row = section(choice);
    row.total += total;
    row.done += done;
  }
  const own = (task: DragTask) =>
    task.project ? byProject.get(task.project) : undefined;
  const taskChoice = (task: DragTask) => {
    const local = own(task);
    const value = local && task.customFields?.[local.name];
    return typeof value === "string" ? value : null;
  };
  // Preserve the order task.list returned, even across project boundaries.
  for (const task of tasks) section(taskChoice(task)).tasks.push(task);
  const rows = [...sections.values()].filter(
    (row) =>
      row.value !== null &&
      (!row.archived || row.total > row.done || row.tasks.length),
  );
  rows.push(section(null));
  const accepts = (task: DragTask, row: Section) => {
    const local = own(task);
    return (
      !!local &&
      !row.archived &&
      (row.value === null ||
        !!local.choices?.some((name) => key(name) === key(row.value)))
    );
  };
  return {
    rows,
    accepts,
    current: (task: DragTask) => sections.get(key(taskChoice(task))),
  };
}
