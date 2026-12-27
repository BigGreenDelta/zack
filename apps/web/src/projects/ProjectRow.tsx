import { Link } from "@tanstack/react-router";
import { memo, useRef } from "react";
import { useRights } from "../groups/rights";
import { useT } from "../i18n";
import { useFocusBack } from "../lib/draft";
import { useProjects } from "../shell/data";
import { sideKey } from "../tasks/labels";
import type { Project } from "../tasks/model";
import { showsSides } from "../tasks/model";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import {
  IconArchive,
  IconComment,
  IconMore,
  IconPencil,
  IconPlus,
} from "../ui/icons";
import { Menu } from "../ui/Menu";
import { ProjectHealthPill } from "./ProjectHealth";
import { StandInline, StandText, useStandDraft, WriteStand } from "./Stand";
import { useProjectDrag } from "./useProjectDrag";

export type ProjectRowProps = {
  project: Project;
  nested?: boolean;
  selected: boolean;
  /** Sub-projects nest one level; a child cannot get children. */
  canNest: boolean;
  onSelect: (project: Project) => void;
  onAddChild: (project: Project) => void;
  onArchive: (project: Project) => void;
  onMove: (project: Project) => void;
  onEdit: (project: Project) => void;
};

/**
 * One project, one row: name (with the focus for products), the current
 * status with its age, and the open count at the right. Everything on the
 * first line sits on it, so names, lights and counts line up row by row.
 */
export const ProjectRow = memo(function ProjectRow({
  project,
  nested = false,
  selected,
  canNest,
  onSelect,
  onAddChild,
  onArchive,
  onEdit,
  onMove,
}: ProjectRowProps) {
  const t = useT();
  const drag = useProjectDrag(project);
  const count = project.open;
  const product = showsSides(project);
  const pending = project.id.startsWith("temp-");
  const { hue } = useProjects();
  const { mayEdit, mayAdmin } = useRights();
  const edits = mayEdit(project.slug);
  const admin = mayAdmin(project);
  const stand = useStandDraft(project);
  const tabIndex = selected ? 0 : -1;
  // Written or cancelled: the keyboard is back on the row.
  const link = useRef<HTMLAnchorElement>(null);
  useFocusBack(stand.draft !== null, link);
  return (
    <div
      ref={drag.ref}
      data-project={project.slug}
      onPointerDown={() => onSelect(project)}
      className={cx(
        "group relative flex items-start gap-3.5 rounded-card py-3 pr-3 pl-4 transition-[background-color] duration-150",
        selected ? "glass-lit" : "hover-fine:bg-fill-1",
        drag.style,
        "select-none",
        pending && "opacity-60",
      )}
    >
      <span className="flex h-[21px] w-[11px] shrink-0 items-center justify-center">
        <Bead hue={hue(project.slug)} size={nested ? 8 : 11} />
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex min-h-[21px] items-center gap-4">
          <div className="flex min-w-0 flex-1 items-baseline gap-2">
            <Link
              ref={link}
              to="/projekte/$slug"
              params={{ slug: project.slug }}
              tabIndex={tabIndex}
              disabled={pending}
              draggable={false}
              onFocus={() => onSelect(project)}
              className={cx(
                "min-w-0 truncate text-title font-semibold text-text outline-none after:absolute after:inset-0 after:rounded-card focus-visible:after:outline-2 focus-visible:after:outline-strom",
                nested && "text-body font-medium",
              )}
            >
              {project.name}
            </Link>
            {product && project.focus && (
              <span className="shrink-0 text-[12.5px] font-medium whitespace-nowrap text-text-2 max-sm:hidden">
                {t("webProjects.focusSide", {
                  side: t(sideKey[project.focus]),
                })}
              </span>
            )}
            {edits && (
              <WriteStand project={project} stand={stand} tabIndex={tabIndex} />
            )}
          </div>
          <div className="flex h-[21px] shrink-0 items-center gap-2.5">
            <ProjectHealthPill project={project} />
            <span
              // One fixed column in one format, right-aligned: the counts line up.
              title={
                product
                  ? `${t(sideKey.sales)} ${count.sales} · ${t(sideKey.produkt)} ${count.produkt}`
                  : undefined
              }
              className={cx(
                "relative z-10 min-w-[5.5rem] text-right text-meta tabular-nums whitespace-nowrap max-sm:min-w-0",
                count.total ? "text-text-2" : "text-text-3",
              )}
            >
              {count.total
                ? t("webProjects.openCount", { count: count.total })
                : t("webProjects.noneOpenLower")}
            </span>
            {edits ? (
              <Menu
                label={t("webProjects.actionsFor", { name: project.name })}
                trigger={
                  <Button
                    variant="ghost"
                    size="sm"
                    square
                    disabled={pending}
                    aria-label={t("webProjects.actionsFor", {
                      name: project.name,
                    })}
                    icon={<IconMore size={14} />}
                    className="relative z-10 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-[popup-open]:opacity-100 pointer-coarse:opacity-100 max-sm:opacity-100"
                  />
                }
                items={[
                  {
                    label: t("webProjects.writeStatus"),
                    icon: <IconComment size={14} />,
                    onSelect: () => stand.open(project.statusText ?? ""),
                  },
                  ...(admin
                    ? [
                        {
                          label: t("webProjects.move"),
                          onSelect: () => onMove(project),
                        },
                        {
                          label: t("webProjects.edit"),
                          icon: <IconPencil size={14} />,
                          onSelect: () => onEdit(project),
                        },
                        ...(canNest
                          ? [
                              {
                                label: t("webProjects.createSubproject"),
                                icon: <IconPlus size={14} />,
                                onSelect: () => onAddChild(project),
                              },
                            ]
                          : []),
                        {
                          label: t("webProjects.archiveAction"),
                          icon: <IconArchive size={14} />,
                          onSelect: () => onArchive(project),
                        },
                      ]
                    : []),
                ]}
              />
            ) : (
              // As wide as the menu, so the counts still line up.
              <span className="w-[30px]" />
            )}
          </div>
        </div>
        {edits ? (
          <StandInline project={project} stand={stand} tabIndex={tabIndex} />
        ) : (
          project.statusText && <StandText project={project} age="inline" />
        )}
      </div>
    </div>
  );
});
