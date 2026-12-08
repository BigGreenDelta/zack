import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { Fragment, useCallback, useEffect, useMemo, useState } from "react";
import { useShortcut } from "../../keyboard/registry";
import { ProjectArchive, useArchivedProjects } from "../../projects/Archive";
import { CreateProject } from "../../projects/CreateProject";
import { archivedProjectsQuery, useProjectActions } from "../../projects/data";
import { ProjectRow } from "../../projects/ProjectRow";
import { ProjectSettings } from "../../projects/ProjectSettings";
import { freshness } from "../../projects/time";
import { rootProjects, useProjects } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { tierHint } from "../../shell/terms";
import { type Project, type Tier, tierLabel, tiers } from "../../tasks/model";
import { Button } from "../../ui/Button";
import { IconPlus } from "../../ui/icons";
import { Menu } from "../../ui/Menu";

export const Route = createFileRoute("/_app/projekte/")({
  validateSearch: (search: Record<string, unknown>): { neu?: true } =>
    search.neu === true ? { neu: true } : {},
  // The archive count is in the header; load it with the page so the
  // header does not grow after first paint.
  loader: ({ context }) => context.queryClient.query(archivedProjectsQuery),
  head: () => ({ meta: [{ title: "Projekte · Zack" }] }),
  component: Projects,
});

type Node = Project & { children: Project[] };

/** Roots per tier; a child whose parent is archived is shown as a root. */
function buildTree(list: Project[]) {
  const byTier = new Map<Tier, Node[]>(tiers.map((tier) => [tier, []]));
  for (const project of rootProjects(list)) {
    byTier.get(project.tier)?.push({
      ...project,
      children: list.filter((child) => child.parentId === project.id),
    });
  }
  return byTier;
}

/** No status yet, or one too old to trust. */
function needsStand(project: Project) {
  return !project.statusAt || freshness(project.statusAt) === "stale";
}

function Projects() {
  const { list } = useProjects();
  const actions = useProjectActions();
  const navigate = useNavigate({ from: Route.fullPath });
  const { neu } = Route.useSearch();
  const tree = useMemo(() => buildTree(list), [list]);
  const [selected, setSelected] = useState<string | null>(null);
  /** Which create row is open: a tier, or a parent project's id. */
  const [creating, setCreating] = useState<string | null>(null);

  const order = useMemo(
    () =>
      tiers.flatMap((tier) =>
        (tree.get(tier) ?? []).flatMap((p) => [p, ...p.children]),
      ),
    [tree],
  );
  const current = order.find((p) => p.slug === selected);
  const createTier = current?.tier ?? "firma";
  useEffect(() => {
    if (!neu) return;
    setCreating(createTier);
    void navigate({
      search: (previous) => ({ ...previous, neu: undefined }),
      replace: true,
      resetScroll: false,
    });
  }, [neu, createTier, navigate]);
  const onSelect = useCallback(
    (project: Project) => setSelected(project.slug),
    [],
  );
  const onAddChild = useCallback(
    (project: Project) => setCreating(project.id),
    [],
  );
  const [editing, setEditing] = useState<Project | null>(null);
  const onEdit = useCallback((project: Project) => setEditing(project), []);
  const onArchive = useCallback(
    (project: Project) => void actions.archive(project),
    [actions],
  );

  const focusRow = (slug: string) =>
    requestAnimationFrame(() => {
      const link = document.querySelector<HTMLElement>(
        `[data-project="${slug}"] a`,
      );
      link?.focus({ preventScroll: true });
      link?.scrollIntoView({ block: "nearest" });
    });
  const move = (delta: number) => {
    if (!order.length) return;
    const index = current
      ? order.indexOf(current)
      : delta > 0
        ? -1
        : order.length;
    const next = order[Math.max(0, Math.min(order.length - 1, index + delta))];
    if (!next) return;
    setSelected(next.slug);
    focusRow(next.slug);
  };
  useShortcut("list.down", () => move(1));
  useShortcut("list.up", () => move(-1));
  useShortcut("list.open", () => {
    if (current)
      void navigate({ to: "/projekte/$slug", params: { slug: current.slug } });
  });
  useShortcut("project.new", () => setCreating(createTier));

  const missing = list.filter(needsStand).length;
  const archived = useArchivedProjects().length;
  const [archiveOpen, setArchiveOpen] = useState(false);
  return (
    <PageColumn>
      <PageHeader
        title="Projekte"
        meta={
          <>
            <span className="tabular">
              {list.length} {list.length === 1 ? "Projekt" : "Projekte"}
            </span>
            {missing > 0 && (
              <>
                <span className="px-1.5 text-text-3">·</span>
                <span className="tabular">{missing} ohne aktuellen Stand</span>
              </>
            )}
            {archived > 0 && (
              <>
                <span className="px-1.5 text-text-3">·</span>
                <button
                  type="button"
                  onClick={() => {
                    setArchiveOpen(true);
                    requestAnimationFrame(() =>
                      document
                        .getElementById("archiv")
                        ?.scrollIntoView({ block: "start" }),
                    );
                  }}
                  className="tabular rounded-[4px] underline-offset-4 outline-none hover-fine:text-text hover-fine:underline focus-visible:outline-solid"
                >
                  {archived} im Archiv
                </button>
              </>
            )}
          </>
        }
        actions={
          // Which area first: each one says what belongs there.
          <Menu
            label="Neues Projekt in …"
            trigger={
              <Button
                icon={<IconPlus size={14} />}
                shortcut="project.new"
                className="max-sm:[&_kbd]:hidden"
              >
                Neues Projekt
              </Button>
            }
            items={tiers.map((tier) => ({
              label: `In ${tierLabel[tier]}`,
              onSelect: () => setCreating(tier),
            }))}
          />
        }
      />
      <div className="flex flex-col gap-8">
        {tiers.map((tier) => {
          const roots = tree.get(tier) ?? [];
          const all = roots.reduce((n, p) => n + 1 + p.children.length, 0);
          return (
            <section key={tier} aria-labelledby={`tier-${tier}`}>
              <div className="px-4 pb-1.5">
                <h2
                  id={`tier-${tier}`}
                  className="flex items-baseline gap-2 text-eyebrow font-semibold text-text-2"
                >
                  {tierLabel[tier]}
                  {all > 0 && (
                    <span className="tabular font-normal text-text-3">
                      {all}
                    </span>
                  )}
                </h2>
                <p className="text-meta text-text-3">{tierHint[tier]}</p>
              </div>
              <div className="flex flex-col gap-0.5">
                {roots.map((project) => (
                  <Fragment key={project.id}>
                    <ProjectRow
                      project={project}
                      selected={project.slug === selected}
                      canNest={!project.parentId}
                      onSelect={onSelect}
                      onAddChild={onAddChild}
                      onArchive={onArchive}
                      onEdit={onEdit}
                    />
                    {(project.children.length > 0 ||
                      creating === project.id) && (
                      <div className="relative ml-[21px] flex flex-col gap-0.5 border-l border-line pl-3">
                        {project.children.map((child) => (
                          <ProjectRow
                            key={child.id}
                            project={child}
                            nested
                            selected={child.slug === selected}
                            canNest={false}
                            onSelect={onSelect}
                            onAddChild={onAddChild}
                            onArchive={onArchive}
                            onEdit={onEdit}
                          />
                        ))}
                        <CreateProject
                          tier={tier}
                          parent={project}
                          open={creating === project.id}
                          onOpenChange={(open) =>
                            setCreating(open ? project.id : null)
                          }
                          onCreated={setSelected}
                        />
                      </div>
                    )}
                  </Fragment>
                ))}
                <CreateProject
                  tier={tier}
                  open={creating === tier}
                  onOpenChange={(open) => setCreating(open ? tier : null)}
                  onCreated={setSelected}
                />
              </div>
            </section>
          );
        })}
      </div>
      <ProjectArchive open={archiveOpen} onOpenChange={setArchiveOpen} />
      {editing && (
        <ProjectSettings
          project={editing}
          open
          onOpenChange={(open) => !open && setEditing(null)}
        />
      )}
    </PageColumn>
  );
}
