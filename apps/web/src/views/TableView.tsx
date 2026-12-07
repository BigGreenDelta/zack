import { useVirtualizer } from "@tanstack/react-virtual";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useShortcut } from "../keyboard/registry";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import {
  dueLabel,
  priorityLabel,
  type Status,
  statusLabel,
  type TaskCard,
  timeAgo,
  weightLabel,
} from "../tasks/model";
import { useTasks } from "../tasks/queries";
import { Avatar } from "../ui/Avatar";
import { cx } from "../ui/cx";
import { EmptyState } from "../ui/EmptyState";
import { IconChevron } from "../ui/icons";
import { MetalFill } from "../ui/Metal";
import type { ViewProps } from "./registry";
import { useTaskKeys } from "./useTaskKeys";

const ROW = 36;
const statusOrder: Status[] = [
  "doing",
  "review",
  "todo",
  "backlog",
  "draft",
  "done",
  "trash",
];
const rank = { high: 0, mid: 1, low: 2, big: 0, hard: 1, easy: 2 } as const;

type Key =
  | "num"
  | "title"
  | "status"
  | "assignee"
  | "project"
  | "weight"
  | "priority"
  | "due"
  | "updated";
type Sort = { key: Key; dir: 1 | -1 } | null;

const columns: { key: Key; label: string; width: string; align?: "end" }[] = [
  { key: "num", label: "ID", width: "w-[72px]" },
  { key: "title", label: "Titel", width: "" },
  { key: "status", label: "Status", width: "w-[136px]" },
  { key: "assignee", label: "Wer", width: "w-[132px]" },
  { key: "project", label: "Projekt", width: "w-[148px]" },
  { key: "weight", label: "Gewicht", width: "w-[80px]" },
  { key: "priority", label: "Prio", width: "w-[68px]" },
  { key: "due", label: "Fällig", width: "w-[76px]" },
  { key: "updated", label: "Geändert", width: "w-[116px]", align: "end" },
];
const ariaSort = (sort: Sort, key: Key) =>
  sort?.key === key ? (sort.dir === 1 ? "ascending" : "descending") : undefined;

/** Dense and sortable; renders only the rows on screen. */
export function TableView({ filter, empty }: ViewProps) {
  const { tasks } = useTasks(filter);
  const actors = useActors();
  const projects = useProjects();
  const me = useMe();
  const openTask = useOpenTask();
  const [sort, setSort] = useState<Sort>(null);
  const [selectedNum, setSelectedNum] = useState<number | null>(null);

  const value = useMemo(() => {
    const name = (task: TaskCard) =>
      task.project ? (projects.bySlug.get(task.project)?.name ?? "") : "";
    const person = (task: TaskCard) =>
      task.assignee
        ? (actors.byHandle.get(task.assignee)?.name ?? task.assignee)
        : "";
    return (task: TaskCard, key: Key): string | number | null => {
      switch (key) {
        case "num":
          return task.num;
        case "title":
          return task.title.toLocaleLowerCase("de");
        case "status":
          return statusOrder.indexOf(task.status);
        case "assignee":
          return person(task).toLocaleLowerCase("de") || null;
        case "project":
          return name(task).toLocaleLowerCase("de") || null;
        case "weight":
          return rank[task.weight];
        case "priority":
          return rank[task.priority];
        case "due":
          return task.dueOn ?? null;
        case "updated":
          return task.updatedAt;
      }
    };
  }, [actors.byHandle, projects.bySlug]);

  const rows = useMemo(() => {
    if (!sort) return tasks;
    return [...tasks].sort((a, b) => {
      const x = value(a, sort.key);
      const y = value(b, sort.key);
      // Empty cells (no date, nobody, no project) go last in both directions.
      if (x === null || y === null)
        return (x === null ? 1 : 0) - (y === null ? 1 : 0) || a.num - b.num;
      return (x < y ? -1 : x > y ? 1 : 0) * sort.dir || a.num - b.num;
    });
  }, [tasks, sort, value]);

  const bodyRef = useRef<HTMLTableSectionElement>(null);
  const [margin, setMargin] = useState(0);
  useLayoutEffect(() => {
    const body = bodyRef.current;
    const main = document.getElementById("main");
    if (body && main)
      setMargin(
        body.getBoundingClientRect().top -
          main.getBoundingClientRect().top +
          main.scrollTop,
      );
  }, []);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => document.getElementById("main"),
    estimateSize: () => ROW,
    overscan: 16,
    scrollMargin: margin,
  });

  const selected = rows.find((task) => task.num === selectedNum) ?? null;
  const move = (delta: number) => {
    if (!rows.length) return;
    const index = selected
      ? rows.indexOf(selected)
      : delta > 0
        ? -1
        : rows.length;
    const next = Math.max(0, Math.min(rows.length - 1, index + delta));
    setSelectedNum(rows[next].num);
    virtualizer.scrollToIndex(next, { align: "auto" });
  };
  useShortcut("list.down", () => move(1));
  useShortcut("list.up", () => move(-1));
  useTaskKeys(selected);

  const toggle = (key: Key) =>
    setSort((current) =>
      current?.key !== key
        ? { key, dir: 1 }
        : current.dir === 1
          ? { key, dir: -1 }
          : null,
    );

  if (!rows.length) return <EmptyState>{empty}</EmptyState>;

  const items = virtualizer.getVirtualItems();
  const before = items.length ? items[0].start - margin : 0;
  const after = items.length
    ? virtualizer.getTotalSize() - (items[items.length - 1].end - margin)
    : 0;

  return (
    <div className="-mx-4 overflow-x-auto sm:mx-0">
      <table className="w-full min-w-[980px] table-fixed border-separate border-spacing-0 text-meta">
        <colgroup>
          {columns.map((column) => (
            <col key={column.key} className={column.width} />
          ))}
        </colgroup>
        <thead>
          <tr>
            {columns.map((column) => (
              <th
                key={column.key}
                scope="col"
                aria-sort={ariaSort(sort, column.key)}
                className="sticky top-0 z-10 border-b border-line bg-bg p-0 text-left font-normal"
              >
                <button
                  type="button"
                  onClick={() => toggle(column.key)}
                  className={cx(
                    "flex h-9 w-full items-center gap-1 px-2.5 text-eyebrow font-medium uppercase outline-none transition-colors duration-150 hover-fine:text-text-2 focus-visible:text-text",
                    column.align === "end" && "justify-end",
                    sort?.key === column.key ? "text-text-2" : "text-text-3",
                  )}
                >
                  {column.label}
                  {sort?.key === column.key && (
                    <IconChevron
                      size={11}
                      className={sort.dir === 1 ? "-rotate-90" : "rotate-90"}
                    />
                  )}
                </button>
              </th>
            ))}
          </tr>
        </thead>
        <tbody ref={bodyRef}>
          {before > 0 && (
            <tr>
              <td colSpan={columns.length} style={{ height: before }} />
            </tr>
          )}
          {items.map((item) => {
            const task = rows[item.index];
            const assignee = task.assignee
              ? actors.byHandle.get(task.assignee)
              : undefined;
            const project = task.project
              ? projects.bySlug.get(task.project)
              : undefined;
            const isSelected = task.num === selectedNum;
            const cell = "h-9 truncate border-b border-line px-2.5";
            return (
              <tr
                key={task.num}
                aria-selected={isSelected}
                onClick={() => {
                  setSelectedNum(task.num);
                  openTask(task.num);
                }}
                className={cx(
                  "group",
                  isSelected ? "bg-surface" : "hover-fine:bg-white/[0.02]",
                  task.status === "draft" && "opacity-70",
                  task.status === "done" && "text-text-3",
                )}
              >
                <td
                  className={cx(
                    cell,
                    "relative font-mono text-[12px] whitespace-nowrap text-text-3",
                  )}
                >
                  {task.priority === "high" && task.status !== "done" && (
                    <MetalFill
                      kind="gold"
                      label="Hohe Priorität"
                      className="absolute top-2 bottom-2 left-0 w-[3px] rounded-full"
                    />
                  )}
                  Z-{task.num}
                </td>
                <td className={cell}>
                  <button
                    type="button"
                    tabIndex={isSelected ? 0 : -1}
                    className={cx(
                      "max-w-full truncate text-left text-body outline-none focus-visible:underline",
                      task.status === "done"
                        ? "text-text-3 line-through"
                        : "text-text",
                      task.status === "draft" && "italic",
                    )}
                  >
                    {task.title}
                  </button>
                </td>
                <td
                  className={cx(
                    cell,
                    task.status === "review" ? "text-gold" : "text-text-2",
                  )}
                >
                  {statusLabel[task.status]}
                  {task.blocker && (
                    <span className="text-warn"> · blockiert</span>
                  )}
                </td>
                <td className={cell}>
                  {assignee ? (
                    <span className="flex min-w-0 items-center gap-2 text-text-2">
                      <Avatar
                        actor={assignee}
                        size="xs"
                        me={assignee.handle === me.handle}
                      />
                      <span
                        className={cx(
                          "truncate",
                          assignee.kind === "agent" && "font-mono text-[12px]",
                        )}
                      >
                        {assignee.kind === "agent"
                          ? assignee.handle
                          : assignee.name}
                      </span>
                    </span>
                  ) : (
                    <span className="text-text-3">–</span>
                  )}
                </td>
                <td className={cx(cell, "text-text-2")}>
                  {project?.name ?? <span className="text-text-3">–</span>}
                </td>
                <td className={cx(cell, "text-text-2")}>
                  {weightLabel[task.weight]}
                </td>
                <td
                  className={cx(
                    cell,
                    task.priority === "high" ? "text-gold" : "text-text-2",
                  )}
                >
                  {priorityLabel[task.priority]}
                </td>
                <td className={cx(cell, "tabular text-text-2")}>
                  {task.dueOn ? (
                    dueLabel(task.dueOn)
                  ) : (
                    <span className="text-text-3">–</span>
                  )}
                </td>
                <td className={cx(cell, "text-right text-text-3")}>
                  {timeAgo(task.updatedAt)}
                </td>
              </tr>
            );
          })}
          {after > 0 && (
            <tr>
              <td colSpan={columns.length} style={{ height: after }} />
            </tr>
          )}
        </tbody>
      </table>
    </div>
  );
}
