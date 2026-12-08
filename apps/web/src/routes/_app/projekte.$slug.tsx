import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { useMemo } from "react";
import { TaskGraph } from "../../graph/TaskGraph";
import { useShortcut } from "../../keyboard/registry";
import { ProjectHeader, StandCard } from "../../projects/ProjectHeader";
import { ProjectTasks, projectTasksQuery } from "../../projects/ProjectTasks";
import { shellQueries, useProjects } from "../../shell/data";
import { PageColumn } from "../../shell/PageHeader";
import { useShell } from "../../shell/shell-state";
import { ProjectTime } from "../../time/TimeSettings";
import { Timeline } from "../../timeline/Timeline";
import { EmptyState } from "../../ui/EmptyState";

const tabs = [
  { id: "aufgaben", label: "Aufgaben" },
  { id: "timeline", label: "Timeline" },
  { id: "graph", label: "Graph" },
] as const;
type Tab = (typeof tabs)[number]["id"];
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
    const next = tabs[Number(event.key) - 1];
    if (next) show(next.id);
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

  const index = tabs.findIndex((t) => t.id === tab);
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
      />
      <StandCard project={project} hue={hue(project.slug)} />
      <ProjectTime project={project} />
      <div
        role="tablist"
        aria-label="Ansicht"
        className="segmented mt-7 mb-5"
        onKeyDown={(event) => {
          const step =
            event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
          if (!step) return;
          event.preventDefault();
          event.stopPropagation();
          const next = tabs[(index + step + tabs.length) % tabs.length];
          show(next.id);
          document.getElementById(`tab-${next.id}`)?.focus();
        }}
      >
        {tabs.map((t, i) => (
          <button
            key={t.id}
            id={`tab-${t.id}`}
            type="button"
            role="tab"
            aria-selected={t.id === tab}
            aria-controls="project-tabpanel"
            tabIndex={t.id === tab ? 0 : -1}
            title={`${t.label} (${i + 1})`}
            onClick={() => show(t.id)}
            className="segment outline-none focus-visible:outline-solid"
          >
            {t.label}
          </button>
        ))}
      </div>
      <div id="project-tabpanel" role="tabpanel" aria-labelledby={`tab-${tab}`}>
        {tab === "aufgaben" && (
          <ProjectTasks project={project} subprojects={children} />
        )}
        {tab === "timeline" && (
          <Timeline project={project} subprojects={children} />
        )}
        {tab === "graph" && <TaskGraph project={project.slug} />}
      </div>
    </PageColumn>
  );
}
