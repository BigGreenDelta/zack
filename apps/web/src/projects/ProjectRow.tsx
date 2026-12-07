import { Link } from "@tanstack/react-router";
import { memo } from "react";
import { type Project, sideLabel } from "../tasks/model";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconMore, IconPlus, IconTrash } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { MetalFill } from "../ui/Metal";
import type { OpenCount } from "./data";
import { StandSnippet } from "./Stand";

/** Rose gold dot for Sales, gunmetal for Produkt, a quiet dot otherwise. */
export function ProjectMark({ project }: { project: Project }) {
  if (project.tier === "produkt" && project.focus)
    return (
      <MetalFill
        kind={project.focus === "sales" ? "rose" : "gunmetal"}
        label={`Fokus ${sideLabel[project.focus]}`}
        className="size-1.5 shrink-0 rounded-full"
      />
    );
  return (
    <span
      aria-hidden="true"
      className="size-1.5 shrink-0 rounded-full bg-text-3/60"
    />
  );
}

/** Open tasks of a product per side; the focus side reads brighter. */
function SideSplit({
  count,
  focus,
}: {
  count?: OpenCount;
  focus: Project["focus"];
}) {
  return (
    <span className="flex items-center gap-4 text-meta tabular max-sm:gap-3">
      {(["sales", "produkt"] as const).map((side) => (
        <span
          key={side}
          className={cx(
            "flex items-center gap-1.5 whitespace-nowrap",
            focus === side || !focus ? "text-text-2" : "text-text-3",
          )}
        >
          <MetalFill
            kind={side === "sales" ? "rose" : "gunmetal"}
            className={cx(
              "h-3 w-[3px] shrink-0 rounded-full",
              focus && focus !== side && "opacity-40",
            )}
          />
          <span className="max-sm:sr-only">{sideLabel[side]}</span>
          <span className={focus === side ? "text-text" : undefined}>
            {count?.[side] ?? 0}
          </span>
        </span>
      ))}
    </span>
  );
}

export type ProjectRowProps = {
  project: Project;
  count?: OpenCount;
  nested?: boolean;
  selected: boolean;
  /** Sub-projects nest one level; a child cannot get children. */
  canNest: boolean;
  onSelect: (project: Project) => void;
  onAddChild: (project: Project) => void;
  onArchive: (project: Project) => void;
};

/**
 * One project, one row: name (with the focus for products), the current
 * status with its age, and the open count at the right.
 */
export const ProjectRow = memo(function ProjectRow({
  project,
  count,
  nested = false,
  selected,
  canNest,
  onSelect,
  onAddChild,
  onArchive,
}: ProjectRowProps) {
  const product = project.tier === "produkt";
  const pending = project.id.startsWith("temp-");
  return (
    <div
      data-project={project.slug}
      onPointerDown={() => onSelect(project)}
      className={cx(
        "group relative flex min-h-[60px] items-center gap-3 rounded-card border py-2.5 pr-2 pl-3.5",
        selected
          ? "border-line-strong bg-surface"
          : "border-transparent hover-fine:bg-white/[0.025]",
        pending && "opacity-60",
      )}
    >
      <ProjectMark project={project} />
      <div className="min-w-0 flex-1">
        <div className="flex min-w-0 items-baseline gap-2">
          <Link
            to="/projekte/$slug"
            params={{ slug: project.slug }}
            tabIndex={selected ? 0 : -1}
            disabled={pending}
            onFocus={() => onSelect(project)}
            className={cx(
              "min-w-0 truncate text-body font-medium text-text outline-none after:absolute after:inset-0 after:rounded-card focus-visible:after:ring-2 focus-visible:after:ring-chrome/50",
              nested && "font-normal",
            )}
          >
            {project.name}
          </Link>
          {product && project.focus && (
            <span className="shrink-0 text-meta whitespace-nowrap text-text-3">
              Fokus {sideLabel[project.focus]}
            </span>
          )}
        </div>
        <StandSnippet project={project} />
      </div>
      <div className="flex shrink-0 items-center gap-1">
        {product ? (
          <SideSplit count={count} focus={project.focus} />
        ) : (
          <span
            className={cx(
              "text-meta tabular whitespace-nowrap",
              count?.total ? "text-text-2" : "text-text-3",
            )}
          >
            {count?.total ? `${count.total} offen` : "nichts offen"}
          </span>
        )}
        <Menu
          label={`Aktionen für ${project.name}`}
          trigger={
            <Button
              variant="ghost"
              size="sm"
              square
              disabled={pending}
              aria-label={`Aktionen für ${project.name}`}
              icon={<IconMore size={14} />}
              className="relative z-10 ml-1 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-[popup-open]:opacity-100 max-sm:opacity-100"
            />
          }
          items={[
            ...(canNest
              ? [
                  {
                    label: "Unterprojekt anlegen",
                    icon: <IconPlus size={14} />,
                    onSelect: () => onAddChild(project),
                  },
                ]
              : []),
            {
              label: "Archivieren",
              icon: <IconTrash size={14} />,
              tone: "danger" as const,
              onSelect: () => onArchive(project),
            },
          ]}
        />
      </div>
    </div>
  );
});
