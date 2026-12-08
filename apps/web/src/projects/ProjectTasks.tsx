import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useShortcut } from "../keyboard/registry";
import { opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { useShell } from "../shell/shell-state";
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
import { FilterBar } from "../views/FilterBar";
import { type AlleSearch, toTaskFilter } from "../views/filters";
import { useRememberedFilters } from "../views/remember";

export const projectTasksQuery = (slug: string, filters: AlleSearch = {}) =>
  opQuery("task.list", {
    ...toTaskFilter(filters),
    project: slug,
    subprojects: true,
    limit: 500,
  });

/** Own tasks first, then one section per sub-project. */
function sections(
  groups: { project: Project; tasks: TaskCard[] }[],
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
  const focus = project.focus;
  const [active, setActive] = useState<Side>(focus ?? "sales");
  const product = project.tier === "produkt";
  useShortcut("list.left", () => setActive("sales"), { enabled: product });
  useShortcut("list.right", () => setActive("produkt"), { enabled: product });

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

  if (!product)
    return (
      <>
        {bar}
        <TaskList sections={sections(groups)} hideProject empty={none} />
      </>
    );

  const sides: Side[] =
    focus === "produkt" ? ["produkt", "sales"] : ["sales", "produkt"];
  const occupied = sides.filter((side) =>
    groups.some((group) => group.tasks.some((t) => t.side === side)),
  );
  const visible = occupied.length ? occupied : [focus ?? "produkt"];
  return (
    <>
      {bar}
      <div
        className={cx(
          "grid gap-x-8 gap-y-3",
          visible.length === 2 && "lg:grid-cols-2",
        )}
      >
        {visible.map((side) => {
          // With a filter on, the number is what is shown, not the project's.
          const count = filtered
            ? groups.reduce(
                (n, g) => n + g.tasks.filter((t) => t.side === side).length,
                0,
              )
            : groups.reduce((n, g) => n + g.project.open[side], 0);
          const emphasized = !focus || focus === side;
          return (
            <section
              key={side}
              aria-label={sideLabel[side]}
              onPointerDown={() => setActive(side)}
              onFocus={() => setActive(side)}
              className={cx(
                "min-w-0",
                visible.length === 2 &&
                  (side === "sales" ? "lg:order-1" : "lg:order-2"),
              )}
            >
              <h2 className="flex h-9 items-center gap-2.5 border-b border-line text-title font-semibold">
                <span className={emphasized ? "text-text" : "text-text-2"}>
                  {sideLabel[side]}
                </span>
                <span className="tabular text-text-3">{count}</span>
                {focus === side && (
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
                  sections={sections(groups, (t) => t.side === side)}
                  hideProject
                  keyboard={visible.length === 1 || active === side}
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
        {sides
          .filter((side) => !visible.includes(side))
          .map((side) => (
            <AddTask key={side} project={project.slug} side={side} />
          ))}
      </div>
    </>
  );
}
