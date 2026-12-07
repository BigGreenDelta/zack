import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { HistoryFeed, HistoryFilter } from "../../history/HistoryFeed";
import { historyQuery } from "../../history/queries";
import { taskIndexQuery } from "../../projects/data";
import { useProjects } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";

type HistorySearch = { von?: string; agents?: true; projekt?: string };

export const Route = createFileRoute("/_app/verlauf")({
  validateSearch: (search: Record<string, unknown>): HistorySearch => ({
    ...(typeof search.von === "string" && /^[a-z0-9-]+$/.test(search.von)
      ? { von: search.von }
      : {}),
    ...(typeof search.projekt === "string" &&
    /^[a-z0-9][a-z0-9-]{0,79}$/.test(search.projekt)
      ? { projekt: search.projekt }
      : {}),
    ...(search.agents === true || search.agents === "1"
      ? { agents: true }
      : {}),
  }),
  loaderDeps: ({ search }) => ({
    actor: search.von,
    agentsOnly: search.agents ?? false,
    project: search.projekt,
  }),
  loader: async ({ context, deps }) => {
    const { queryClient } = context;
    await Promise.all([
      queryClient.infiniteQuery(historyQuery(deps)).catch(() => null),
      queryClient.query(taskIndexQuery).catch(() => null),
    ]);
  },
  head: () => ({ meta: [{ title: "Verlauf · Zack" }] }),
  component: Verlauf,
});

function Verlauf() {
  const { von, agents = false, projekt } = Route.useSearch();
  const { list } = useProjects();
  const navigate = useNavigate({ from: Route.fullPath });
  return (
    <PageColumn>
      <PageHeader
        title="Verlauf"
        meta="Wer hat was geändert. Jede Änderung lässt sich rückgängig machen."
      />
      <div className="mb-3 px-3.5 max-sm:px-0">
        <select
          aria-label="Nach Projekt filtern"
          value={projekt ?? ""}
          className="h-8 max-w-full rounded-control border border-line-strong bg-surface px-2 text-meta text-text-2"
          onChange={(event) => {
            const value = event.currentTarget.value;
            void navigate({
              search: (previous) => ({
                ...previous,
                projekt: value || undefined,
              }),
              replace: true,
            });
          }}
        >
          <option value="">Alle Projekte</option>
          {projekt && !list.some((item) => item.slug === projekt) && (
            <option value={projekt}>{projekt}</option>
          )}
          {list.map((item) => (
            <option key={item.id} value={item.slug}>
              {item.name}
            </option>
          ))}
        </select>
      </div>
      <HistoryFilter
        actor={von}
        agentsOnly={agents}
        onChange={(next) =>
          void navigate({
            search: (previous) => ({
              ...previous,
              von: next.actor,
              agents: next.agentsOnly || undefined,
            }),
            replace: true,
          })
        }
      />
      <HistoryFeed actor={von} agentsOnly={agents} project={projekt} />
    </PageColumn>
  );
}
