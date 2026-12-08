import { useQuery } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";
import { opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import { type TaskCard, type TaskFilter, timeAgo } from "../tasks/model";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { EmptyState } from "../ui/EmptyState";
import { Input } from "../ui/Input";
import { IconChevron, IconTrash, IconUndo } from "../ui/icons";

export const trashFilter: TaskFilter = { statuses: ["trash"], limit: 200 };
/** Restoring needs a reason of at least this many characters. */
const MIN_REASON = 3;

/** Full, directly visible trash list for /backlog?tab=papierkorb. */
export function TrashList({ tasks: raw }: { tasks?: TaskCard[] }) {
  const { data = [] } = useQuery({
    ...opQuery("task.list", trashFilter),
    enabled: raw === undefined,
  });
  const source = raw ?? data;
  const tasks = [...source].sort((a, b) =>
    (b.trashedAt ?? "").localeCompare(a.trashedAt ?? ""),
  );
  if (!tasks.length)
    return (
      <EmptyState hint="Verworfene und abgelaufene Aufgaben landen hier und lassen sich mit einem kurzen Grund zurückholen.">
        Der Papierkorb ist leer.
      </EmptyState>
    );
  return (
    <div className="-mx-3.5 flex flex-col gap-0.5">
      {tasks.map((task) => (
        <TrashRow key={task.num} task={task} />
      ))}
    </div>
  );
}

/**
 * Collapsible trash disclosure kept for any caller that embeds trash inline.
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
        className="press flex h-9 items-center gap-2 rounded-control px-3.5 text-meta text-text-3 outline-none transition-colors duration-150 hover-fine:text-text-2 focus-visible:outline-solid max-sm:h-11 pointer-coarse:h-11"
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
        <div id={listId} className="mt-1">
          <TrashList tasks={data} />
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

  const restore = (status: "backlog" | "todo" = "backlog") => {
    if (!ready) return;
    setAsking(false);
    void actions
      .restore(task, reason.trim(), status)
      .catch(() => setAsking(true));
  };

  return (
    <div className="rounded-card px-3.5 py-2.5 hover-fine:bg-fill-1">
      <div className="flex min-h-10 items-start gap-3 sm:items-center">
        <span className="mt-1 flex size-[18px] shrink-0 items-center justify-center text-text-3 sm:mt-0">
          <IconTrash size={14} />
        </span>
        <div className="min-w-0 flex-1">
          <button
            type="button"
            onClick={() => openTask(task.num)}
            className="block w-full text-left outline-none focus-visible:underline"
          >
            <span className="block truncate text-body font-medium text-text-2 max-sm:line-clamp-2 max-sm:whitespace-normal">
              {task.title}
            </span>
            <span className="mt-0.5 block truncate text-meta text-text-3">
              {project ? `${project.name} · ` : ""}
              {task.trashedAt
                ? `${timeAgo(task.trashedAt)} weggeworfen`
                : "Weggeworfen"}
            </span>
          </button>
          {!asking && (
            <div className="mt-2 hidden max-sm:flex">
              <Button
                size="sm"
                variant="secondary"
                icon={<IconUndo size={14} />}
                className="h-11 px-4"
                onClick={() => setAsking(true)}
              >
                Zurückholen
              </Button>
            </div>
          )}
        </div>
        {!asking && (
          <Button
            size="sm"
            variant="ghost"
            icon={<IconUndo size={14} />}
            className="max-sm:hidden pointer-coarse:h-11"
            onClick={() => setAsking(true)}
          >
            Zurückholen
          </Button>
        )}
      </div>
      {asking && (
        <form
          className="mt-2 flex items-center gap-2 py-1 pl-[30px] max-sm:flex-col max-sm:items-stretch max-sm:pl-0"
          onSubmit={(event) => {
            event.preventDefault();
            restore("backlog");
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
            className="h-9 text-meta max-sm:h-11"
          />
          <div className="flex shrink-0 flex-wrap gap-2">
            <Button
              size="md"
              variant="secondary"
              type="submit"
              disabled={!ready}
              className="max-sm:h-11 pointer-coarse:h-11"
            >
              In den Backlog
            </Button>
            <Button
              size="md"
              variant="ghost"
              disabled={!ready}
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => restore("todo")}
            >
              In Heute
            </Button>
            <Button
              size="md"
              variant="ghost"
              className="max-sm:h-11 pointer-coarse:h-11"
              onClick={() => setAsking(false)}
            >
              Abbrechen
            </Button>
          </div>
        </form>
      )}
    </div>
  );
}
