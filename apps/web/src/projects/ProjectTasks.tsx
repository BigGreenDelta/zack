import { useQuery } from "@tanstack/react-query";
import { useId, useRef, useState } from "react";
import { useT } from "../i18n";
import { useShortcut } from "../keyboard/registry";
import { opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { useShell } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import {
  type Project,
  type Side,
  sideLabel,
  type TaskCard,
} from "../tasks/model";
import { TaskList, type TaskSection } from "../tasks/TaskList";
import { cx } from "../ui/cx";
import { IconPlus } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { useMediaQuery } from "../ui/media";
import { toast } from "../ui/Toast";
import { FilterBar } from "../views/FilterBar";
import { type AlleSearch, toTaskFilter } from "../views/filters";
import { useRememberedFilters } from "../views/remember";
import { useTaskSideDrag } from "./task-side-drag";

export const projectTasksQuery = (slug: string, filters: AlleSearch = {}) =>
  opQuery("task.list", {
    ...toTaskFilter(filters),
    project: slug,
    subprojects: true,
    limit: 500,
  });

type TaskGroup = { project: Project; tasks: TaskCard[] };

/** Own tasks first, then one section per sub-project. */
function sections(
  groups: TaskGroup[],
  keep: (task: TaskCard) => boolean = () => true,
): TaskSection[] {
  return groups.map(({ project, tasks }, index) => ({
    id: project.slug,
    label: index === 0 ? undefined : project.name,
    tasks: tasks.filter(keep),
  }));
}

function AddTask({ project, side }: { project: string; side: Side }) {
  const { openComposer } = useShell();
  return (
    <button
      type="button"
      onClick={() => openComposer({ project, side })}
      className="press group mt-1 flex h-11 w-full items-center gap-3 rounded-card px-0.5 text-meta font-medium text-text-2 outline-none transition-colors duration-150 hover-fine:text-text focus-visible:outline-solid"
    >
      <span className="grid size-[22px] place-items-center rounded-full border border-dashed border-white/35">
        <IconPlus size={12} />
      </span>
      <span className="flex-1 text-left">Aufgabe für {sideLabel[side]}</span>
      <Kbd
        shortcut="newTask"
        className="opacity-0 transition-opacity duration-150 group-hover:opacity-100"
      />
    </button>
  );
}

/**
 * The tasks of a project. Products get two columns, Sales | Produkt, with
 * the focus side emphasized; ← → moves the keyboard between them.
 */
export function ProjectTasks({
  project,
  subprojects,
}: {
  project: Project;
  subprojects: Project[];
}) {
  const me = useMe();
  const [filters, setFilters] = useRememberedFilters(
    me.id,
    `projekt.${project.slug}`,
  );
  const filtered = Object.keys(filters).some((key) => key !== "ordnung");
  const { data, isPending } = useQuery(
    projectTasksQuery(project.slug, filters),
  );
  const groups = [project, ...subprojects].map((p) => ({
    project: p,
    tasks: data?.filter((task) => task.project === p.slug) ?? [],
  }));
  // Nothing yet: keep the space so the page does not jump when tasks arrive.
  if (isPending) return <div className="min-h-48" />;

  // Nothing to filter in an empty project; the bar stays while a filter is on.
  const bar =
    (data?.length ?? 0) > 0 || filtered ? (
      <div className="pb-3">
        <FilterBar
          search={filters}
          onChange={setFilters}
          showStatus
          showProject={false}
        />
      </div>
    ) : null;
  const none = filtered
    ? "Nichts passt zu diesen Filtern."
    : "Nichts offen in diesem Projekt.";

  if (project.tier !== "produkt")
    return (
      <>
        {bar}
        <TaskList sections={sections(groups)} hideProject empty={none} />
      </>
    );

  return (
    <>
      {bar}
      <ProductTaskSides
        key={project.slug}
        project={project}
        groups={groups}
        filters={filters}
        filtered={filtered}
      />
    </>
  );
}

const sides: Side[] = ["sales", "produkt"];
const otherSide = (side: Side | null) =>
  side === "sales" ? "produkt" : "sales";

function ProductTaskSides({
  project,
  groups,
  filters,
  filtered,
}: {
  project: Project;
  groups: TaskGroup[];
  filters: AlleSearch;
  filtered: boolean;
}) {
  const t = useT();
  const me = useMe();
  const { selected } = useShell();
  const actions = useTaskActions();
  const [active, setActive] = useState<Side>(
    project.focus ??
      (groups.some((group) => group.tasks.some((task) => task.side === "sales"))
        ? "sales"
        : "produkt"),
  );
  const [selection, setSelection] = useState<{ side: Side; num: number }>();
  const [saving, setSaving] = useState(false);
  const [promoted, setPromoted] = useState<{
    num: number;
    side: Side;
    updatedAt: string;
  }>();
  const pending = useRef<number | undefined>(undefined);
  const tabId = useId();
  const narrow = useMediaQuery("(width < 64rem)");
  const bySlug = new Map(groups.map((group) => [group.project.slug, group]));
  const tasks = groups.flatMap((group) => group.tasks);
  const newestFirst =
    filters.ordnung === "geaendert" ||
    (filters.status === "done" && filters.ordnung !== "faellig");
  const editable = (task: TaskCard) =>
    me.kind === "human" &&
    task.status !== "trash" &&
    task.project !== null &&
    bySlug.get(task.project)?.project.tier === "produkt";
  const move = (num: number, side: Side, focusRow = false) => {
    const task = tasks.find((task) => task.num === num);
    if (
      !task ||
      !editable(task) ||
      pending.current !== undefined ||
      (task.side ?? "produkt") === side
    )
      return false;
    pending.current = num;
    setSaving(true);
    if (newestFirst) setPromoted({ num, side, updatedAt: task.updatedAt });
    setActive(side);
    setSelection(focusRow ? { side, num } : undefined);
    void actions
      .update(
        task,
        { side },
        {
          undoLabel: t(
            side === "sales"
              ? "projectTaskSide.movedSales"
              : "projectTaskSide.movedProduct",
          ),
          inline: true,
        },
      )
      .catch(() => {
        drag.abandonLanding();
        drag.snapshot();
        const original = task.side ?? "produkt";
        setActive(original);
        setSelection(focusRow ? { side: original, num } : undefined);
        toast.error(t("projectTaskSide.moveFailed"));
      })
      .finally(() => {
        pending.current = undefined;
        setSaving(false);
      });
    return true;
  };
  const drag = useTaskSideDrag(move);
  const moving = tasks.find((task) => task.num === drag.preview?.num);
  const placeholder =
    moving && (moving.side ?? "produkt") !== drag.preview?.target
      ? drag.preview
      : undefined;

  const activate = (side: Side, event: KeyboardEvent) => {
    setActive(side);
    if (
      event.target instanceof HTMLElement &&
      event.target.getAttribute("role") === "tab"
    )
      (side === "sales" ? drag.salesTab : drag.productTab).current?.focus();
  };
  useShortcut("list.left", (event) => activate("sales", event));
  useShortcut("list.right", (event) => activate("produkt", event));
  const moveSelected = (event: KeyboardEvent, destination: Side) => {
    const focused =
      event.target instanceof Element
        ? event.target.closest<HTMLElement>("[data-task]")
        : undefined;
    const num = focused ? Number(focused.dataset.task) : selected?.num;
    if (num !== undefined) move(num, destination, true);
  };
  useShortcut("task.moveLeft", (event) => moveSelected(event, "sales"));
  useShortcut("task.moveRight", (event) => moveSelected(event, "produkt"));

  return (
    <div ref={drag.scope}>
      <div
        role="tablist"
        aria-label={t("projectTaskSide.sides")}
        className="mb-3 flex gap-2 lg:hidden"
      >
        {sides.map((side) => (
          <button
            key={side}
            ref={side === "sales" ? drag.salesTab : drag.productTab}
            id={`${tabId}-${side}`}
            type="button"
            role="tab"
            tabIndex={active === side ? 0 : -1}
            aria-selected={active === side}
            aria-controls={`${tabId}-panel-${side}`}
            className={cx(
              "press min-h-11 rounded-full px-4 text-meta font-medium",
              active === side ? "glass-lit text-text" : "text-text-2",
              drag.preview?.target === side &&
                "bg-strom/15 ring-1 ring-strom/60",
            )}
            onClick={() => setActive(side)}
          >
            {t(
              side === "sales"
                ? "projectTaskSide.sales"
                : "projectTaskSide.product",
            )}
          </button>
        ))}
      </div>
      <div className="grid gap-x-8 gap-y-3 lg:grid-cols-2">
        {sides.map((side) => {
          const previewTask = placeholder?.target === side ? moving : undefined;
          const rows = sections(
            groups,
            (task) => (task.side ?? "produkt") === side,
          );
          for (const section of rows) {
            const all = bySlug.get(section.id)?.tasks ?? [];
            if (previewTask?.project === section.id) {
              const index = newestFirst
                ? 0
                : all
                    .slice(0, all.indexOf(previewTask))
                    .filter((task) => (task.side ?? "produkt") === side).length;
              section.tasks.splice(index, 0, previewTask);
            }
            // The side edit is the latest change until the server supplies its timestamp.
            if (newestFirst && promoted?.side === side) {
              const index = section.tasks.findIndex(
                (task) =>
                  task.num === promoted.num &&
                  task.updatedAt === promoted.updatedAt,
              );
              if (index >= 0)
                section.tasks.unshift(...section.tasks.splice(index, 1));
            }
          }
          // With a filter on, the number is what is shown, not the project's.
          const count = filtered
            ? groups.reduce(
                (n, g) =>
                  n +
                  g.tasks.filter((task) => (task.side ?? "produkt") === side)
                    .length,
                0,
              )
            : groups.reduce((n, g) => n + g.project.open[side], 0);
          const emphasized = !project.focus || project.focus === side;
          return (
            <section
              key={side}
              id={`${tabId}-panel-${side}`}
              ref={side === "sales" ? drag.sales : drag.product}
              data-project-side={side}
              role={narrow ? "tabpanel" : undefined}
              aria-labelledby={narrow ? `${tabId}-${side}` : undefined}
              aria-label={narrow ? undefined : sideLabel[side]}
              onPointerDown={() => setActive(side)}
              onFocus={() => setActive(side)}
              className={cx(
                "min-w-0 rounded-card transition-[background-color,box-shadow] duration-150 motion-reduce:transition-none",
                active !== side && "hidden lg:block",
                placeholder?.target === side &&
                  "bg-strom/8 ring-1 ring-strom/45",
              )}
            >
              <h2 className="flex h-9 items-center gap-2.5 border-b border-line text-title font-semibold">
                <span className={emphasized ? "text-text" : "text-text-2"}>
                  {sideLabel[side]}
                </span>
                <span className="tabular text-text-3">{count}</span>
                {project.focus === side && (
                  <span className="ml-auto rounded-full bg-strom/18 px-2.5 py-0.5 text-[12px] font-semibold text-[#cfdcff] shadow-[inset_0_0_0_1px_rgb(111_157_255/0.45)]">
                    Fokus
                  </span>
                )}
              </h2>
              <div
                className={cx(
                  "transition-opacity duration-150",
                  !emphasized &&
                    "opacity-[0.85] focus-within:opacity-100 hover-fine:opacity-100",
                )}
              >
                <TaskList
                  sections={rows}
                  hideProject
                  keyboard={active === side}
                  selectNum={
                    selection?.side === side ? selection.num : undefined
                  }
                  rowRef={(task, element) =>
                    editable(task) && !saving
                      ? drag.bindRow(task, element)
                      : undefined
                  }
                  rowMenuItem={(task) => {
                    if (!editable(task)) return;
                    const destination = otherSide(task.side);
                    return {
                      label: t(
                        destination === "sales"
                          ? "projectTaskSide.moveSales"
                          : "projectTaskSide.moveProduct",
                      ),
                      shortcut:
                        destination === "sales"
                          ? "task.moveLeft"
                          : "task.moveRight",
                      disabled: saving,
                      onSelect: () => {
                        move(task.num, destination, true);
                      },
                    };
                  }}
                  dragNum={drag.preview?.num}
                  placeholder={previewTask ? placeholder : undefined}
                  empty={
                    <span className="text-text-3">
                      {filtered ? "Nichts passt." : "Nichts offen."}
                    </span>
                  }
                  footer={<AddTask project={project.slug} side={side} />}
                />
              </div>
            </section>
          );
        })}
      </div>
    </div>
  );
}
