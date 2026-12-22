import { useT } from "../i18n";
import type { TaskDrop } from "../tasks/task-drag";
import { dropClass, useDraggingTask, useTaskDrop } from "../tasks/task-drag";
import { cx } from "../ui/cx";
import { IconBacklog, IconFolder, IconPin, IconToday } from "../ui/icons";
import { useProjects } from "./data";

/**
 * Where a held task can go, besides a desk: my day, the backlog, the pinboard
 * and every project. It lies over the right edge only while a task is held,
 * so filing stays one gesture without a rail that is always there.
 */
export function DropTray() {
  const t = useT();
  const held = useDraggingTask();
  const projects = useProjects();
  if (!held) return null;
  return (
    <aside className="glass-float fixed top-[72px] right-[18px] bottom-[176px] z-40 hidden w-[300px] flex-col gap-0.5 overflow-y-auto rounded-window p-2.5 md:flex">
      <Target drop={{ kind: "today" }} label={t("nav.today")}>
        <IconToday size={16} />
      </Target>
      <Target drop={{ kind: "backlog" }} label={t("nav.backlog")}>
        <IconBacklog size={16} />
      </Target>
      <Target drop={{ kind: "pinboard" }} label={t("nav.pinboard")}>
        <IconPin size={16} />
      </Target>
      <h2 className="px-3 pt-3 pb-1 text-eyebrow font-semibold text-text-3">
        {t("nav.projects")}
      </h2>
      {projects.list.map((project) => (
        <Target
          key={project.slug}
          drop={{ kind: "project", slug: project.slug, name: project.name }}
          label={project.name}
        >
          <IconFolder size={16} />
        </Target>
      ))}
    </aside>
  );
}

function Target({
  drop,
  label,
  children,
}: {
  drop: TaskDrop;
  label: string;
  children: React.ReactNode;
}) {
  const target = useTaskDrop<HTMLDivElement>(drop);
  return (
    <div
      ref={target.ref}
      data-drop={drop.kind}
      className={cx(
        "flex min-h-10 items-center gap-2.5 rounded-control px-3 text-[14.5px] font-medium text-text transition-[background-color] duration-100 [&>svg]:shrink-0 [&>svg]:text-text-2",
        dropClass[target.phase],
      )}
    >
      {children}
      <span className="truncate">{label}</span>
    </div>
  );
}
