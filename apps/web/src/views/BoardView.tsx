import {
  draggable,
  dropTargetForElements,
  monitorForElements,
} from "@atlaskit/pragmatic-drag-and-drop/element/adapter";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { useShortcut } from "../keyboard/registry";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import type { TaskCard } from "../tasks/model";
import { useTasks } from "../tasks/queries";
import { Avatar } from "../ui/Avatar";
import { cx } from "../ui/cx";
import { IconCheck, WeightGlyph } from "../ui/icons";
import { MetalFill } from "../ui/Metal";
import type { ViewProps } from "./registry";
import { useTaskKeys } from "./useTaskKeys";

export const columns = ["backlog", "todo", "doing", "review"] as const;
type Column = (typeof columns)[number];
const columnLabel: Record<Column, string> = {
  backlog: "Backlog",
  todo: "Offen",
  doing: "In Arbeit",
  review: "Freigabe",
};
const isColumn = (value: unknown): value is Column =>
  columns.includes(value as Column);

/**
 * Backlog, Offen, In Arbeit, Freigabe. Cards move by drag and drop or with
 * Shift+←/→; both are optimistic and undoable.
 */
export function BoardView({ filter }: ViewProps) {
  const { tasks } = useTasks({ ...filter, statuses: [...columns] });
  const actions = useTaskActions();
  const [selectedNum, setSelectedNum] = useState<number | null>(null);
  const byColumn = useMemo(
    () =>
      Object.fromEntries(
        columns.map((column) => [
          column,
          tasks.filter((task) => task.status === column),
        ]),
      ) as Record<Column, TaskCard[]>,
    [tasks],
  );
  const selected = tasks.find((task) => task.num === selectedNum) ?? null;
  const [dragging, setDragging] = useState(false);

  const move = (task: TaskCard, status: Column) => {
    if (task.status === status) return;
    void actions.setStatus(
      task,
      status,
      `Nach „${columnLabel[status]}“ verschoben`,
    );
  };
  const moveRef = useRef(move);
  moveRef.current = move;
  const actionsRef = useRef(actions);
  actionsRef.current = actions;

  // One monitor for the whole board: the drop decides the new status.
  const tasksRef = useRef(tasks);
  tasksRef.current = tasks;
  useEffect(
    () =>
      monitorForElements({
        canMonitor: ({ source }) => typeof source.data.num === "number",
        onDragStart: () => setDragging(true),
        onDrop: ({ source, location }) => {
          setDragging(false);
          const target = location.current.dropTargets[0]?.data;
          const status = target?.status;
          const task = tasksRef.current.find((t) => t.num === source.data.num);
          if (task && target?.done) actionsRef.current.complete(task);
          else if (task && isColumn(status)) {
            setSelectedNum(task.num);
            moveRef.current(task, status);
          }
        },
      }),
    [],
  );

  // Keyboard: J/K within a column, ←/→ across, Shift+←/→ moves the card.
  const position = () => {
    if (!selected || !isColumn(selected.status)) return null;
    const column = columns.indexOf(selected.status);
    const index = byColumn[selected.status].findIndex(
      (task) => task.num === selected.num,
    );
    return { column, index };
  };
  const select = (column: number, index: number) => {
    const list = byColumn[columns[column]];
    const task = list[Math.max(0, Math.min(list.length - 1, index))];
    if (!task) return;
    setSelectedNum(task.num);
    document
      .querySelector(`[data-board-card="${task.num}"]`)
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  };
  const first = () => {
    const column = columns.findIndex((c) => byColumn[c].length);
    if (column >= 0) select(column, 0);
  };
  const vertical = (delta: number) => {
    const at = position();
    if (!at) return first();
    select(at.column, at.index + delta);
  };
  const horizontal = (delta: number) => {
    const at = position();
    if (!at) return first();
    for (
      let column = at.column + delta;
      column >= 0 && column < columns.length;
      column += delta
    ) {
      if (byColumn[columns[column]].length) return select(column, at.index);
    }
  };
  const shift = (delta: number) => {
    const at = position();
    if (!selected || !at) return;
    const target = columns[at.column + delta];
    if (target) move(selected, target);
  };
  useShortcut("list.down", () => vertical(1));
  useShortcut("list.up", () => vertical(-1));
  useShortcut("list.right", () => horizontal(1));
  useShortcut("list.left", () => horizontal(-1));
  useShortcut("task.moveRight", () => shift(1));
  useShortcut("task.moveLeft", () => shift(-1));
  useTaskKeys(selected);

  return (
    <div className="-mx-4 overflow-x-auto px-4 pb-4 sm:-mx-8 sm:px-8">
      <div className="grid min-w-[1000px] grid-cols-4 gap-3">
        {columns.map((column) => (
          <BoardColumn
            key={column}
            status={column}
            tasks={byColumn[column]}
            selectedNum={selected?.num ?? null}
            onSelect={setSelectedNum}
          />
        ))}
      </div>
      {dragging && <DoneTarget />}
    </div>
  );
}

/** Appears at the right edge while a card is dragged: drop to finish it. */
function DoneTarget() {
  const ref = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState(false);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    return dropTargetForElements({
      element,
      getData: () => ({ done: true }),
      canDrop: ({ source }) => typeof source.data.num === "number",
      onDragEnter: () => setOver(true),
      onDragLeave: () => setOver(false),
      onDrop: () => setOver(false),
    });
  }, []);
  return (
    <div
      ref={ref}
      className={cx(
        "fixed top-24 right-3 bottom-6 z-20 flex w-14 items-center justify-center rounded-panel border border-dashed transition-[opacity,background-color,border-color] duration-150 ease-[var(--ease-out)] starting:opacity-0",
        over
          ? "border-ok/60 bg-ok/[0.08] text-ok"
          : "glass border-line-strong text-text-2",
      )}
    >
      <span className="flex rotate-180 items-center gap-2 text-meta font-medium [writing-mode:vertical-rl]">
        <IconCheck size={14} className="rotate-90" />
        Erledigt
      </span>
    </div>
  );
}

function BoardColumn({
  status,
  tasks,
  selectedNum,
  onSelect,
}: {
  status: Column;
  tasks: TaskCard[];
  selectedNum: number | null;
  onSelect: (num: number) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState(false);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    return dropTargetForElements({
      element,
      getData: () => ({ status }),
      canDrop: ({ source }) => typeof source.data.num === "number",
      onDragEnter: ({ source }) => setOver(source.data.status !== status),
      onDragLeave: () => setOver(false),
      onDrop: () => setOver(false),
    });
  }, [status]);
  return (
    <section
      ref={ref}
      aria-label={columnLabel[status]}
      className={cx(
        "flex min-h-[60vh] flex-col rounded-panel border p-1.5 transition-[background-color,border-color] duration-150",
        over
          ? "border-white/20 bg-white/[0.04]"
          : "border-transparent bg-white/[0.012]",
      )}
    >
      <h2 className="flex items-center gap-2 px-2.5 pt-2 pb-3 text-meta font-medium text-text-2">
        {status === "review" ? (
          <MetalFill kind="gold" className="size-1.5 rounded-full" />
        ) : (
          <span
            aria-hidden="true"
            className={cx(
              "size-1.5 rounded-full",
              status === "doing" ? "bg-chrome" : "bg-text-3",
            )}
          />
        )}
        {columnLabel[status]}
        <span className="tabular text-text-3">{tasks.length}</span>
      </h2>
      <div className="flex flex-col gap-1.5">
        {tasks.map((task) => (
          <BoardCard
            key={task.num}
            task={task}
            selected={task.num === selectedNum}
            onSelect={onSelect}
          />
        ))}
      </div>
    </section>
  );
}

const BoardCard = memo(function BoardCard({
  task,
  selected,
  onSelect,
}: {
  task: TaskCard;
  selected: boolean;
  onSelect: (num: number) => void;
}) {
  const ref = useRef<HTMLButtonElement>(null);
  const [dragging, setDragging] = useState(false);
  const actors = useActors();
  const projects = useProjects();
  const me = useMe();
  const openTask = useOpenTask();
  const assignee = task.assignee ? actors.byHandle.get(task.assignee) : null;
  const project = task.project ? projects.bySlug.get(task.project) : null;

  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    return draggable({
      element,
      getInitialData: () => ({ num: task.num, status: task.status }),
      onDragStart: () => setDragging(true),
      onDrop: () => setDragging(false),
    });
  }, [task.num, task.status]);

  return (
    <button
      ref={ref}
      type="button"
      data-board-card={task.num}
      aria-current={selected || undefined}
      onClick={() => {
        onSelect(task.num);
        openTask(task.num);
      }}
      className={cx(
        "group relative flex w-full flex-col gap-2 rounded-card border bg-surface px-3 py-2.5 text-left outline-none transition-[border-color,opacity] duration-150 focus-visible:ring-2 focus-visible:ring-chrome/50",
        selected
          ? "border-white/25"
          : "border-line hover-fine:border-line-strong",
        dragging && "opacity-40",
      )}
    >
      {task.blocker ? (
        <span
          aria-hidden="true"
          className="absolute top-2.5 bottom-2.5 left-0 w-[3px] rounded-full bg-warn"
        />
      ) : task.priority === "high" ? (
        <MetalFill
          kind="gold"
          label="Hohe Priorität"
          className="absolute top-2.5 bottom-2.5 left-0 w-[3px] rounded-full"
        />
      ) : null}
      <span className="line-clamp-3 text-body font-medium break-words text-text">
        {task.title}
      </span>
      {task.blocker && (
        <span className="line-clamp-1 text-meta text-warn">
          <span className="sr-only">Blockiert: </span>
          {task.blocker}
        </span>
      )}
      <span className="flex min-w-0 items-center gap-2 text-meta text-text-3">
        <span className="shrink-0 font-mono whitespace-nowrap text-[12px]">
          Z-{task.num}
        </span>
        {project && (
          <span className="truncate text-text-2">{project.name}</span>
        )}
        <span className="ml-auto flex shrink-0 items-center gap-2">
          {task.side && (
            <MetalFill
              kind={task.side === "sales" ? "rose" : "gunmetal"}
              className="size-1.5 rounded-full"
            />
          )}
          {assignee ? (
            <Avatar
              actor={assignee}
              size="xs"
              me={assignee.handle === me.handle}
            />
          ) : (
            <span
              className="size-5 rounded-full border border-dashed border-text-3/60"
              title="Niemand zugewiesen"
            />
          )}
          <WeightGlyph weight={task.weight} />
        </span>
      </span>
    </button>
  );
});
