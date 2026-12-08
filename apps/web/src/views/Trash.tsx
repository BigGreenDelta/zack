import { useQuery } from "@tanstack/react-query";
import { useId, useState } from "react";
import { opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import { type TaskCard, type TaskFilter, timeAgo } from "../tasks/model";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconChevron, IconTrash, IconUndo } from "../ui/icons";

export const trashFilter: TaskFilter = { statuses: ["trash"], limit: 200 };
/**
 * The trash heap, collapsed under the backlog. Getting something back out is
 * one click, and undoable like any other action.
 */
export function Trash() {
  const [open, setOpen] = useState(false);
  const { data = [] } = useQuery(opQuery("task.list", trashFilter));
  const tasks = [...data].sort((a, b) =>
    (b.trashedAt ?? "").localeCompare(a.trashedAt ?? ""),
  );
  const listId = useId();
  const count =
    data.length >= (trashFilter.limit ?? 0) ? `${data.length}+` : data.length;
  return (
    <section className="mt-14">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={listId}
        onClick={() => setOpen(!open)}
        className="press flex h-9 items-center gap-2 rounded-control px-3.5 text-meta text-text-3 outline-none transition-colors duration-150 hover-fine:text-text-2 focus-visible:outline-solid"
      >
        <IconChevron
          size={14}
          className={cx(
            "transition-transform duration-150",
            open ? "rotate-90" : "rotate-0",
          )}
        />
        Papierkorb
        {data.length > 0 && <span className="tabular">{count}</span>}
      </button>
      {open && (
        <div id={listId} className="mt-1 flex flex-col gap-0.5">
          {tasks.length ? (
            tasks.map((task) => <TrashRow key={task.num} task={task} />)
          ) : (
            <p className="px-3.5 py-3 text-meta text-text-3">
              Der Papierkorb ist leer.
            </p>
          )}
        </div>
      )}
    </section>
  );
}

function TrashRow({ task }: { task: TaskCard }) {
  const projects = useProjects();
  const actions = useTaskActions();
  const openTask = useOpenTask();
  const project = task.project ? projects.bySlug.get(task.project) : undefined;

  // Errors are shown as a toast by the action runner.
  const restore = () =>
    actions
      .run({
        task,
        name: "task.restore",
        input: { id: task.num },
        patch: { status: "backlog" },
        undoLabel: "Zurückgeholt",
      })
      .catch(() => undefined);

  return (
    <div className="rounded-card px-3.5 py-2 hover-fine:bg-white/[0.02]">
      <div className="flex min-h-9 items-center gap-3">
        <span className="flex size-[18px] shrink-0 items-center justify-center text-text-3">
          <IconTrash size={14} />
        </span>
        <button
          type="button"
          onClick={() => openTask(task.num)}
          className="min-w-0 flex-1 text-left outline-none focus-visible:underline"
        >
          <span className="block truncate text-body text-text-2">
            {task.title}
          </span>
          <span className="block truncate text-meta text-text-3">
            {project ? `${project.name} · ` : ""}
            {task.trashedAt
              ? `${timeAgo(task.trashedAt)} weggeworfen`
              : "Weggeworfen"}
          </span>
        </button>
        <Button
          size="sm"
          variant="ghost"
          icon={<IconUndo size={14} />}
          onClick={restore}
        >
          Zurückholen
        </Button>
      </div>
    </div>
  );
}
