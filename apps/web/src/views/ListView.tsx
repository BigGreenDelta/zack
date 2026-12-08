import { useMemo } from "react";
import { type Status, statusLabel } from "../tasks/model";
import { useTasks } from "../tasks/queries";
import { TaskList } from "../tasks/TaskList";
import type { ViewProps } from "./registry";

const order: Status[] = ["doing", "review", "todo", "backlog", "draft", "done"];

/** The plain list, grouped by status; the default view. */
export function ListView({ filter, empty, emptyHint, emptyAction }: ViewProps) {
  const { tasks } = useTasks(filter);
  const sections = useMemo(
    () =>
      order.map((status) => ({
        id: status,
        label: statusLabel[status],
        tasks: tasks.filter((task) => task.status === status),
      })),
    [tasks],
  );
  return (
    <TaskList
      sections={sections}
      empty={empty}
      emptyHint={emptyHint}
      emptyAction={emptyAction}
    />
  );
}
