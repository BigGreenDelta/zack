import { useQueries } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { useShortcut } from "../keyboard/registry";
import { opQuery } from "../lib/api";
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
import { MetalFill } from "../ui/Metal";

export const projectTasksQuery = (slug: string) =>
  opQuery("task.list", { project: slug, limit: 500 });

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

function AddTask({ project, side }: { project: string; side?: Side }) {
  const { openComposer } = useShell();
  return (
    <button
      type="button"
      onClick={() => openComposer({ project, side })}
      className="press group mt-1 flex h-11 items-center gap-3 rounded-card px-3.5 text-meta text-text-3 outline-none transition-colors duration-150 hover-fine:bg-white/[0.025] hover-fine:text-text-2 focus-visible:ring-2 focus-visible:ring-chrome/50"
    >
      <span className="flex size-[18px] items-center justify-center">
        <IconPlus size={14} />
      </span>
      <span className="flex-1 text-left">
        {side ? `Aufgabe für ${sideLabel[side]}` : "Aufgabe hinzufügen"}
      </span>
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
  const family = useMemo(
    () => [project, ...subprojects],
    [project, subprojects],
  );
  const results = useQueries({
    queries: family.map((p) => projectTasksQuery(p.slug)),
  });
  const groups = family.map((p, index) => ({
    project: p,
    tasks: results[index]?.data ?? [],
  }));
  const loading = results.some((r) => r.isPending);
  const focus = project.focus;
  const [active, setActive] = useState<Side>(focus ?? "sales");
  const product = project.tier === "produkt";
  useShortcut("list.left", () => setActive("sales"), { enabled: product });
  useShortcut("list.right", () => setActive("produkt"), { enabled: product });

  // Nothing yet: keep the space so the page does not jump when tasks arrive.
  if (loading) return <div className="min-h-48" />;

  if (!product)
    return (
      <TaskList
        sections={sections(groups)}
        hideProject
        empty="Nichts offen in diesem Projekt."
        footer={<AddTask project={project.slug} />}
      />
    );

  const sides: Side[] =
    focus === "produkt" ? ["produkt", "sales"] : ["sales", "produkt"];
  return (
    <div className="grid gap-x-8 gap-y-10 lg:grid-cols-2">
      {sides.map((side) => {
        const count = groups.reduce(
          (n, g) => n + g.tasks.filter((t) => t.side === side).length,
          0,
        );
        const emphasized = !focus || focus === side;
        return (
          <section
            key={side}
            aria-label={sideLabel[side]}
            onPointerDown={() => setActive(side)}
            onFocus={() => setActive(side)}
            className={cx(
              "min-w-0",
              side === "sales" ? "lg:order-1" : "lg:order-2",
            )}
          >
            <h2 className="flex h-8 items-center gap-2.5 px-3.5 text-eyebrow font-medium uppercase">
              <MetalFill
                kind={side === "sales" ? "rose" : "gunmetal"}
                className="h-3.5 w-[3px] rounded-full"
              />
              <span className={emphasized ? "text-text" : "text-text-3"}>
                {sideLabel[side]}
              </span>
              <span className="tabular text-text-3">{count}</span>
              {focus === side && (
                <span className="ml-auto text-meta normal-case tracking-normal text-text-2">
                  Fokus
                </span>
              )}
            </h2>
            <div
              className={cx(
                "transition-opacity duration-150",
                !emphasized &&
                  "opacity-70 focus-within:opacity-100 hover-fine:opacity-100",
              )}
            >
              <TaskList
                sections={sections(groups, (t) => t.side === side)}
                hideProject
                keyboard={active === side}
                empty={<span className="text-text-3">Nichts offen.</span>}
                footer={<AddTask project={project.slug} side={side} />}
              />
            </div>
          </section>
        );
      })}
    </div>
  );
}
