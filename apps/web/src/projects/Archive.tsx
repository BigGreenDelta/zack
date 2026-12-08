import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { useProjects } from "../shell/data";
import { type Project, tierLabel } from "../tasks/model";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { IconChevron } from "../ui/icons";
import { allProjectsQuery, useProjectActions } from "./data";
import { ago } from "./time";

export function useArchivedProjects() {
  const { data } = useQuery(allProjectsQuery);
  return useMemo(
    () =>
      (data ?? [])
        .filter((p) => p.archivedAt)
        .sort((a, b) => (b.archivedAt ?? "").localeCompare(a.archivedAt ?? "")),
    [data],
  );
}

function ArchivedRow({ project }: { project: Project }) {
  const actions = useProjectActions();
  const { hue } = useProjects();
  return (
    <li className="flex min-h-12 items-center gap-3.5 rounded-[14px] py-1.5 pr-1.5 pl-4">
      <Bead hue={hue(project.slug) ?? project.color ?? undefined} size={9} />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-body font-medium text-text-2">
          {project.name}
        </span>
        <span className="block text-meta text-text-3">
          {tierLabel[project.tier]}
          {project.archivedAt && (
            <>
              {" "}
              · archiviert{" "}
              <time dateTime={project.archivedAt} suppressHydrationWarning>
                {ago(project.archivedAt)}
              </time>
            </>
          )}
        </span>
      </span>
      <Button
        size="sm"
        variant="ghost"
        onClick={() => void actions.restore(project).catch(() => {})}
      >
        Wiederherstellen
      </Button>
    </li>
  );
}

/**
 * Archived projects, folded away at the end of the Projekte page. Archiving
 * hides a project everywhere else; this is where it can come back.
 */
export function ProjectArchive({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const archived = useArchivedProjects();
  if (!archived.length) return null;
  return (
    <section id="archiv" aria-labelledby="archiv-heading" className="mt-10">
      <h2 id="archiv-heading">
        <button
          type="button"
          aria-expanded={open}
          aria-controls="archiv-list"
          onClick={() => onOpenChange(!open)}
          className="press flex h-9 items-center gap-2 rounded-[10px] px-4 text-eyebrow font-semibold text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:h-11"
        >
          <IconChevron
            size={12}
            className={
              open
                ? "rotate-90 transition-transform duration-150 ease-[var(--ease-out)]"
                : "transition-transform duration-150 ease-[var(--ease-out)]"
            }
          />
          Archiv
          <span className="tabular font-normal text-text-3">
            {archived.length}
          </span>
        </button>
      </h2>
      {open && (
        <>
          <p className="px-4 pb-2 text-meta text-text-3">
            Archivierte Projekte sind überall sonst ausgeblendet. Ihre Aufgaben
            und ihr Verlauf bleiben erhalten.
          </p>
          <ul id="archiv-list" className="flex flex-col gap-0.5">
            {archived.map((project) => (
              <ArchivedRow key={project.id} project={project} />
            ))}
          </ul>
        </>
      )}
    </section>
  );
}
