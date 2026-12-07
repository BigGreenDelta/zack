import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { HistoryFeed, HistoryFilter } from "../../history/HistoryFeed";
import { opQuery } from "../../lib/api";
import { taskIndexQuery } from "../../projects/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";

type HistorySearch = { von?: string; agents?: true };

export const Route = createFileRoute("/_app/verlauf")({
  validateSearch: (search: Record<string, unknown>): HistorySearch => ({
    ...(typeof search.von === "string" && /^[a-z0-9-]+$/.test(search.von)
      ? { von: search.von }
      : {}),
    ...(search.agents === true || search.agents === "1"
      ? { agents: true }
      : {}),
  }),
  loaderDeps: ({ search }) => ({ von: search.von }),
  loader: async ({ context, deps }) => {
    const { queryClient } = context;
    await Promise.all([
      queryClient
        .query(opQuery("history.list", { actor: deps.von, limit: 100 }))
        .catch(() => null),
      queryClient.query(taskIndexQuery).catch(() => null),
    ]);
  },
  head: () => ({ meta: [{ title: "Verlauf · Zack" }] }),
  component: Verlauf,
});

function Verlauf() {
  const { von, agents = false } = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  return (
    <PageColumn>
      <PageHeader
        title="Verlauf"
        meta="Wer hat was geändert. Jede Änderung lässt sich rückgängig machen."
      />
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
      <HistoryFeed actor={von} agentsOnly={agents} />
    </PageColumn>
  );
}
