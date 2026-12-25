import { useEffect } from "react";
import { useViewOnly } from "../groups/rights";
import { useShortcut } from "../keyboard/registry";
import { useOpenTask, useShell } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import type { TaskCard } from "../tasks/model";

/**
 * The single-key task actions (Enter X S B A P #) for the task a board or a
 * table has selected, the same as in `TaskList`. Also tells the shell what
 * is selected, so the palette acts on it.
 */
export function useTaskKeys(selected: TaskCard | null) {
  const shell = useShell();
  const actions = useTaskActions();
  const openTask = useOpenTask();
  const { setSelected } = shell;
  useEffect(() => setSelected(selected), [selected, setSelected]);
  useEffect(() => () => setSelected(null), [setSelected]);

  const act = (run: (task: TaskCard) => void) => () => {
    if (selected) run(selected);
  };
  const viewOnly = useViewOnly();
  const write = (run: (task: TaskCard) => void) =>
    act((task) => viewOnly(task) || run(task));
  useShortcut(
    "list.open",
    act((task) => openTask(task.num)),
  );
  useShortcut(
    "task.done",
    write((task) =>
      task.status === "draft" ? actions.reject(task) : actions.complete(task),
    ),
  );
  useShortcut("task.start", write(actions.toggleStart));
  useShortcut("task.backlog", write(actions.toBacklog));
  useShortcut(
    "task.assign",
    write((task) =>
      task.status === "draft"
        ? actions.approve(task)
        : shell.openPicker("assignee", task),
    ),
  );
  useShortcut(
    "task.priority",
    write((task) => shell.openPicker("priority", task)),
  );
  useShortcut(
    "task.project",
    write((task) => shell.openPicker("project", task)),
  );
  useShortcut(
    "task.plan",
    write((task) => {
      if (!["draft", "done", "trash"].includes(task.status))
        shell.openPicker("plan", task);
    }),
  );
}
