import { useQuery } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";
import { opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import { type TaskCard, type TaskFilter, timeAgo } from "../tasks/model";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Input } from "../ui/Input";
import { IconChevron, IconTrash, IconUndo } from "../ui/icons";

export const trashFilter: TaskFilter = { statuses: ["trash"], limit: 200 };
/** Restoring needs a reason of at least this many characters. */
const MIN_REASON = 3;

/**
 * The trash heap, collapsed under the backlog. Getting something back out
 * should hurt a little: it takes a typed reason, stored as a comment.
 */
export function Trash({ defaultOpen = false }: { defaultOpen?: boolean }) {
  const [open, setOpen] = useState(defaultOpen);
  const sectionRef = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!defaultOpen) return;
    setOpen(true);
    sectionRef.current?.scrollIntoView({ behavior: "instant", block: "start" });
  }, [defaultOpen]);
  const { data = [] } = useQuery(opQuery("task.list", trashFilter));
  const tasks = [...data].sort((a, b) =>
    (b.trashedAt ?? "").localeCompare(a.trashedAt ?? ""),
  );
  const listId = useId();
  const count =
    data.length >= (trashFilter.limit ?? 0) ? `${data.length}+` : data.length;
  return (
    <section ref={sectionRef} id="papierkorb" className="mt-14">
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
  const [asking, setAsking] = useState(false);
  const [reason, setReason] = useState("");
  const project = task.project ? projects.bySlug.get(task.project) : undefined;
  const ready = reason.trim().length >= MIN_REASON;
  const reasonId = useId();

  const restore = () => {
    if (!ready) return;
    setAsking(false);
    void actions
      .run({
        task,
        name: "task.restore",
        input: { id: task.num, reason: reason.trim() },
        patch: { status: "backlog" },
        undoLabel: "Zurückgeholt",
      })
      .catch(() => setAsking(true));
  };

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
        {!asking && (
          <Button
            size="sm"
            variant="ghost"
            icon={<IconUndo size={14} />}
            onClick={() => setAsking(true)}
          >
            Zurückholen
          </Button>
        )}
      </div>
      {asking && (
        <form
          className="flex items-center gap-2 py-1 pl-[30px] max-sm:flex-col max-sm:items-stretch max-sm:pl-0"
          onSubmit={(event) => {
            event.preventDefault();
            restore();
          }}
        >
          <label htmlFor={reasonId} className="sr-only">
            Warum soll die Aufgabe zurück?
          </label>
          <Input
            id={reasonId}
            autoFocus
            value={reason}
            maxLength={1500}
            placeholder="Warum soll sie zurück?"
            onChange={(event) => setReason(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.stopPropagation();
                setAsking(false);
              }
            }}
            className="h-9 text-meta"
          />
          <div className="flex shrink-0 gap-2">
            <Button size="md" variant="ghost" onClick={() => setAsking(false)}>
              Abbrechen
            </Button>
            <Button size="md" type="submit" disabled={!ready}>
              In den Backlog
            </Button>
          </div>
        </form>
      )}
    </div>
  );
}
