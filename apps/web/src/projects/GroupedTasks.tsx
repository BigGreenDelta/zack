import { type ReactNode, useEffect, useState } from "react";
import { type TaskField, useTaskFields } from "../fields/data";
import { GroupedField } from "../fields/FieldMeta";
import { useRights } from "../groups/rights";
import { useT } from "../i18n";
import { useMe } from "../shell/data";
import { useShell } from "../shell/shell-state";
import type { Project, TaskCard } from "../tasks/model";
import { TaskList } from "../tasks/TaskList";
import {
  type DragTask,
  dropClass,
  type TaskDrop,
  useDropByKey,
  useTaskDrop,
} from "../tasks/task-drag";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { IconChevron, IconPlus } from "../ui/icons";
import { choiceSections } from "./choice-sections";

type Destination = {
  target: Extract<TaskDrop, { kind: "choice" }>;
  accepts: (task: DragTask) => boolean;
  onLand?: () => void;
};

/** Rows and headings are separate drop targets so virtualized lists work too. */
function Drop({
  destination,
  children,
}: {
  destination: Destination;
  children: ReactNode;
}) {
  const drop = useTaskDrop<HTMLDivElement>(destination.target, destination);
  return (
    <div
      ref={drop.ref}
      className={cx("rounded-control", dropClass[drop.phase])}
    >
      {children}
    </div>
  );
}

function useFolded(key: string) {
  const [folded, set] = useState(new Set<string>());
  useEffect(() => {
    try {
      set(new Set(JSON.parse(localStorage.getItem(key) ?? "[]")));
    } catch {
      set(new Set());
    }
  }, [key]);
  const toggle = (id: string) => {
    const next = new Set(folded);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    set(next);
    try {
      localStorage.setItem(key, JSON.stringify([...next]));
    } catch {
      // The fold still works when storage is blocked.
    }
  };
  return { folded, toggle };
}

export function GroupedTasks({
  project,
  tasks,
  loading,
}: {
  project: Project;
  tasks?: TaskCard[];
  loading: boolean;
}) {
  // A dormant child can have visible tasks without a project list entry.
  const fields = useTaskFields([
    project.slug,
    ...new Set(tasks?.map((task) => task.project)),
  ]);
  const field = fields?.find((item) => item.id === project.grouping?.fieldId);
  if (!field || !fields || !tasks || loading)
    return <div className="min-h-48" />;
  return (
    <GroupedField.Provider value={field.name.toLowerCase()}>
      <Sections key={field.id} {...{ project, field, fields, tasks }} />
    </GroupedField.Provider>
  );
}

function Sections({
  project,
  field,
  fields,
  tasks,
}: {
  project: Project;
  field: TaskField;
  fields: TaskField[];
  tasks: TaskCard[];
}) {
  const t = useT();
  const me = useMe();
  const { mayEdit } = useRights();
  const { openComposer } = useShell();
  const { folded, toggle } = useFolded(`zack.sections.${me.id}.${field.id}`);
  const [moving, setMoving] = useState<number[]>([]);
  const [focus, setFocus] = useState<number>();
  const dropByKey = useDropByKey();
  const { rows, current, accepts } = choiceSections(
    field,
    fields,
    tasks,
    project.grouping?.progress ?? [],
  );
  type Row = (typeof rows)[number];
  const editable = (task: DragTask) =>
    me.kind === "human" && task.status !== "trash" && mayEdit(task.project);
  const label = (row: Row) =>
    row.value ?? t("fields.noChoice", { field: field.name });
  const destination = (row: Row): Destination => ({
    target: {
      kind: "choice",
      field: field.name,
      value: row.value,
      label: label(row),
    },
    accepts: (task) => editable(task) && accepts(task, row),
    onLand: folded.has(row.value ?? "")
      ? () => toggle(row.value ?? "")
      : undefined,
  });
  const canMove = (members: TaskCard[], row: Row) =>
    members.length > 0 &&
    members.every((task) => editable(task) && accepts(task, row)) &&
    members.some((task) => current(task) !== row);
  const find = (num: number) => tasks.find((task) => task.num === num);
  const move = (members: TaskCard[], row: Row, resolve = find) => {
    if (!canMove(members, row)) return;
    const to = destination(row);
    const first = members.find((task) => current(task) !== row);
    if (!first) return;
    if (folded.has(row.value ?? "")) toggle(row.value ?? "");
    dropByKey(first, to.target, undefined, members, resolve, to.accepts);
    setFocus(first.num);
  };
  const chosen = moving.flatMap((id) => find(id) ?? []);
  return (
    <>
      <TaskList
        hideProject={project.slug}
        selectionKey={field.id}
        selectNum={focus}
        onSelectionFocused={() => setFocus(undefined)}
        sectionMenu={(members) =>
          rows.some((row) => canMove(members, row))
            ? {
                label: t("fields.moveGroup"),
                onSelect: () => setMoving(members.map((task) => task.num)),
              }
            : undefined
        }
        onMoveSide={(task, side, members, resolve) => {
          const from = current(task);
          if (!from) return;
          const step = side === "sales" ? -1 : 1;
          const selected = members ?? [task];
          for (
            let index = rows.indexOf(from) + step;
            rows[index];
            index += step
          ) {
            if (canMove(selected, rows[index]))
              return move(selected, rows[index], resolve);
          }
        }}
        sections={rows.map((row) => {
          const id = row.value ?? "";
          const open = !folded.has(id);
          const to = destination(row);
          const wrap = (children: ReactNode) =>
            row.archived ? children : <Drop destination={to}>{children}</Drop>;
          const title = label(row);
          return {
            id,
            label: title,
            tasks: open ? row.tasks : [],
            wrapRow: wrap,
            header: wrap(
              <div
                data-group={id}
                className="mt-3 flex min-h-11 items-center gap-2 border-b border-line px-3.5"
              >
                <h2 className="min-w-0 flex-1">
                  <button
                    type="button"
                    aria-expanded={open}
                    onClick={() => toggle(id)}
                    className="press flex min-h-11 w-full items-center gap-2 rounded-control text-left outline-none focus-visible:outline-solid"
                  >
                    <IconChevron
                      size={12}
                      className={cx(
                        "shrink-0 text-text-2 transition-transform",
                        open && "rotate-90",
                      )}
                    />
                    <span className="flex min-w-0 flex-wrap items-center gap-x-3">
                      <span className="text-title font-semibold text-text [overflow-wrap:anywhere]">
                        {title}
                      </span>
                      <span className="flex items-center gap-2 text-meta tabular-nums text-text-2">
                        {row.total > 0 && (
                          <span
                            aria-hidden="true"
                            className="h-1.5 w-14 overflow-hidden rounded-full bg-fill-3 max-sm:hidden"
                          >
                            <span
                              className="block h-full rounded-full bg-strom"
                              style={{
                                width: `${(row.done / row.total) * 100}%`,
                              }}
                            />
                          </span>
                        )}
                        {t("fields.progress", {
                          done: row.done,
                          total: row.total,
                        })}
                      </span>
                    </span>
                  </button>
                </h2>
                {!row.archived && mayEdit(project.slug) && (
                  <button
                    type="button"
                    className="press flex min-h-11 shrink-0 items-center gap-1.5 rounded-control px-2 text-meta font-medium text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid"
                    onClick={() => {
                      if (!open) toggle(id);
                      openComposer({
                        project: project.slug,
                        customFields: { [field.name]: row.value },
                      });
                    }}
                  >
                    <IconPlus size={13} />
                    {t("fields.groupAdd")}
                  </button>
                )}
              </div>,
            ),
          };
        })}
      />
      <Dialog
        open={moving.length > 0}
        onOpenChange={(open) => {
          if (!open) setMoving([]);
        }}
        title={t("fields.moveGroup")}
        className="w-[min(440px,calc(100vw-32px))]"
      >
        <div className="flex flex-col gap-1 px-4 pb-5">
          {rows
            .filter((row) => canMove(chosen, row))
            .map((row) => (
              <button
                type="button"
                key={row.value ?? ""}
                className="press min-h-11 rounded-control px-3 text-left text-body hover-fine:bg-fill-2 focus-visible:outline-solid [overflow-wrap:anywhere]"
                onClick={() => {
                  setMoving([]);
                  move(chosen, row);
                }}
              >
                {label(row)}
              </button>
            ))}
          <p className="px-3 pt-2 text-meta text-text-2 max-sm:hidden">
            {t("fields.moveKeys")}
          </p>
        </div>
      </Dialog>
    </>
  );
}
