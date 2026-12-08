import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { useMemo } from "react";
import { ProjectAssets } from "../../asse/Overview";
import { TaskGraph } from "../../graph/TaskGraph";
import { useShortcut } from "../../keyboard/registry";
import { ProjectBudget, ProjectOrigin } from "../../projects/ProjectGlance";
import { ProjectHeader, StandCard } from "../../projects/ProjectHeader";
import { ProjectTasks, projectTasksQuery } from "../../projects/ProjectTasks";
import { areasQuery, useAreaOn } from "../../shell/areas";
import { shellQueries, useProjects } from "../../shell/data";
import { PageColumn } from "../../shell/PageHeader";
import { useShell } from "../../shell/shell-state";
import { areaViews, type ProjectView } from "../../shell/views";
import { Timeline } from "../../timeline/Timeline";
import { EmptyState } from "../../ui/EmptyState";
import { docsQuery } from "../../wiki/actions";

const viewLabel: Record<ProjectView, string> = {
  aufgaben: "Aufgaben",
  timeline: "Timeline",
  graph: "Graph",
};
/** Keys 1, 2, 3 follow the tabs, then the menu's views. */
const viewOrder = [...areaViews.projekt.tabs, ...areaViews.projekt.more];
type Tab = ProjectView;
type ProjectSearch = { tab?: Exclude<Tab, "aufgaben"> };

export const Route = createFileRoute("/_app/projekte/$slug")({
  validateSearch: (search: Record<string, unknown>): ProjectSearch =>
    search.tab === "timeline" || search.tab === "graph"
      ? { tab: search.tab }
      : {},
  loader: async ({ context, params }) => {
    const { queryClient } = context;
    const [projects] = await Promise.all([
      queryClient.query(shellQueries.projects),
      queryClient.query(projectTasksQuery(params.slug)).catch(() => null),
      // The header links the project's documents; no line growing later.
      queryClient
        .query(areasQuery)
        .then((areas) =>
          areas.some((area) => area.id === "wiki" && area.enabled)
            ? queryClient.query(docsQuery).catch(() => null)
            : null,
        ),
    ]);
    const project = projects.find((p) => p.slug === params.slug);
    return { name: project?.name };
  },
  head: ({ loaderData }) => ({
    meta: [{ title: `${loaderData?.name ?? "Projekt"} · Zack` }],
  }),
  component: ProjectPage,
});

function ProjectPage() {
  const { slug } = Route.useParams();
  const { tab = "aufgaben" } = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  const { list, bySlug, byId, hue } = useProjects();
  const { openComposer } = useShell();
  const project = bySlug.get(slug);
  const time = useAreaOn("time");
  const asse = useAreaOn("asse");
  const ideas = useAreaOn("ideas");
  const children = useMemo(
    () => (project ? list.filter((p) => p.parentId === project.id) : []),
    [list, project],
  );
  const parent = project?.parentId ? byId.get(project.parentId) : undefined;
  const show = (next: Tab) =>
    void navigate({
      search: (previous) => ({
        ...previous,
        tab: next === "aufgaben" ? undefined : next,
      }),
      replace: true,
      resetScroll: false,
    });
  useShortcut("project.tab", (event) => {
    const next = viewOrder[Number(event.key) - 1];
    if (next) show(next);
  });
  useShortcut(
    "newTask",
    () =>
      project && openComposer({ project: project.slug, side: project.focus }),
    { enabled: project !== undefined },
  );

  if (!project)
    return (
      <PageColumn>
        <EmptyState
          action={
            <Link
              to="/projekte"
              className="text-meta text-text-2 underline-offset-4 hover-fine:underline"
            >
              Alle Projekte
            </Link>
          }
        >
          Dieses Projekt gibt es nicht oder es ist archiviert.
        </EmptyState>
      </PageColumn>
    );

  return (
    <PageColumn wide={project.tier === "produkt"}>
      <ProjectHeader
        project={project}
        parent={parent}
        open={
          project.open.total +
          children.reduce((n, child) => n + child.open.total, 0)
        }
        hue={hue(project.slug)}
        views={{
          describe: (view) => ({ label: viewLabel[view] }),
          value: tab,
          onChange: show,
        }}
      />
      {tab === "aufgaben" && (
        <div className="mb-6">
          <StandCard project={project} hue={hue(project.slug)} />
          {time && <ProjectBudget project={project} />}
          {ideas && <ProjectOrigin slug={slug} />}
        </div>
      )}
      <div role="tabpanel" aria-label={viewLabel[tab]}>
        {tab === "aufgaben" && (
          <>
            <ProjectTasks project={project} subprojects={children} />
            {asse && (
              <div className="mt-8 empty:hidden">
                <ProjectAssets slug={slug} />
              </div>
            )}
          </>
        )}
        {tab === "timeline" && (
          <Timeline project={project} subprojects={children} />
        )}
        {tab === "graph" && <TaskGraph project={project.slug} />}
      </div>
    </PageColumn>
  );
}
