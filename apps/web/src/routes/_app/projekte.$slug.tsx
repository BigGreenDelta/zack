import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { t as translate } from "@zack/i18n";
import { useMemo } from "react";
import { ProjectAssets } from "../../asse/Overview";
import { ProjectCrm } from "../../crm/ProjectCrm";
import { TaskGraph } from "../../graph/TaskGraph";
import { useRights } from "../../groups/rights";
import { type PlainKey, useT } from "../../i18n";
import { useShortcut } from "../../keyboard/registry";
import { ProjectBrief } from "../../projects/ProjectBrief";
import { ProjectBudget, ProjectOrigin } from "../../projects/ProjectGlance";
import { ProjectHeader, StandCard } from "../../projects/ProjectHeader";
import { ProjectTasks } from "../../projects/ProjectTasks";
import { projectTasksQuery } from "../../projects/queries";
import { areasQuery, useAreaOn } from "../../shell/areas";
import { shellQueries, useProjects } from "../../shell/data";
import { PageColumn } from "../../shell/PageHeader";
import { useShell } from "../../shell/shell-state";
import { areaViews, type ProjectView } from "../../shell/views";
import { showsSides } from "../../tasks/model";
import { Timeline } from "../../timeline/Timeline";
import { EmptyState } from "../../ui/EmptyState";
import { docsQuery } from "../../wiki/actions";

const viewKey: Record<Exclude<ProjectView, "crm">, PlainKey> = {
  aufgaben: "webRoutes.projectViewTasks",
  timeline: "webRoutes.projectViewTimeline",
  graph: "webRoutes.projectViewGraph",
};
// i18n-ignore: product term, identical in German and English
const CRM_LABEL = "CRM";
/** Keys 1, 2, 3 follow the tabs, then the menu's views. */
const viewOrder = [...areaViews.projekt.tabs, ...areaViews.projekt.more];
type Tab = ProjectView;
type ProjectSearch = { tab?: Exclude<Tab, "aufgaben">; kontakt?: string };

export const Route = createFileRoute("/_app/projekte/$slug")({
  validateSearch: (search: Record<string, unknown>): ProjectSearch =>
    search.tab === "crm" || search.tab === "timeline" || search.tab === "graph"
      ? {
          tab: search.tab,
          ...(search.tab === "crm" &&
            typeof search.kontakt === "string" && { kontakt: search.kontakt }),
        }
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
  head: ({ loaderData, match }) => ({
    meta: [
      {
        title: translate(match.context.language, "webRoutes.projectPageTitle", {
          name:
            loaderData?.name ??
            translate(match.context.language, "labels.fieldProject"),
        }),
      },
    ],
  }),
  component: ProjectPage,
});

function ProjectPage() {
  const t = useT();
  const { slug } = Route.useParams();
  const { tab = "aufgaben", kontakt } = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  const { list, bySlug, byId, hue } = useProjects();
  const { openComposer } = useShell();
  const { mayEdit } = useRights();
  const project = bySlug.get(slug);
  const time = useAreaOn("time");
  const asse = useAreaOn("asse");
  const ideas = useAreaOn("ideas");
  const children = useMemo(
    () => (project ? list.filter((p) => p.parentId === project.id) : []),
    [list, project],
  );
  const parent = project?.parentId ? byId.get(project.parentId) : undefined;
  // "CRM" is the same word in every language the app speaks.
  const viewLabel = (view: Tab) =>
    view === "crm" ? CRM_LABEL : t(viewKey[view]);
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
    { enabled: project !== undefined && mayEdit(slug) },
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
              {t("webRoutes.allProjects")}
            </Link>
          }
        >
          {t("webRoutes.projectMissing")}
        </EmptyState>
      </PageColumn>
    );

  return (
    <PageColumn wide={showsSides(project)}>
      <ProjectHeader
        project={project}
        parent={parent}
        open={
          project.open.total +
          children.reduce((n, child) => n + child.open.total, 0)
        }
        hue={hue(project.slug)}
        views={{
          describe: (view) => ({ label: viewLabel(view) }),
          value: tab,
          onChange: show,
        }}
      />
      {tab === "aufgaben" && (
        <div className="mb-4">
          <StandCard project={project} />
          <ProjectBrief key={slug} slug={slug}>
            {time && <ProjectBudget project={project} />}
            {ideas && <ProjectOrigin slug={slug} />}
          </ProjectBrief>
        </div>
      )}
      <div role="tabpanel" aria-label={viewLabel(tab)}>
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
        {tab === "crm" && (
          <ProjectCrm
            project={project}
            selected={kontakt ?? null}
            onSelect={(id) =>
              void navigate({
                search: (previous) => ({
                  ...previous,
                  kontakt: id ?? undefined,
                }),
                replace: id === null,
                resetScroll: false,
              })
            }
          />
        )}
        {tab === "graph" && <TaskGraph project={project.slug} />}
      </div>
    </PageColumn>
  );
}
