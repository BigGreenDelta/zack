import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useCallback, useEffect } from "react";
import { HistoryFeed, HistoryFilter } from "../../history/HistoryFeed";
import { historyQuery } from "../../history/queries";
import { useEchoGuard } from "../../lib/draft";
import { taskIndexQuery } from "../../projects/data";
import { useProjects } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { IconSearch } from "../../ui/icons";

type HistorySearch = {
  suche?: string;
  vorwoche?: true;
  von?: string;
  agents?: true;
  projekt?: string;
};

export const Route = createFileRoute("/_app/verlauf")({
  validateSearch: (search: Record<string, unknown>): HistorySearch => ({
    suche:
      typeof search.suche === "string" ? search.suche.slice(0, 160) : undefined,
    vorwoche: search.vorwoche === true ? true : undefined,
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
    query: search.suche,
    lastWeek: search.vorwoche,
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

/** The search field: it searches while you type, a moment after you stop. */
function SearchField({
  value,
  onChange,
}: {
  value?: string;
  onChange: (next: string | undefined) => void;
}) {
  // Follows the address bar only for changes that did not start here; the
  // answer to our own search must not overwrite what was typed since.
  const { text, setText, sending } = useEchoGuard(value);
  const send = (next: string | undefined) => {
    sending(next);
    onChange(next);
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: send is rebuilt every render
  useEffect(() => {
    const next = text.trim() || undefined;
    if (next === value) return;
    const timer = setTimeout(() => send(next), 300);
    return () => clearTimeout(timer);
  }, [text, value]);
  return (
    <label className="well flex h-11 min-w-0 flex-[1_1_220px] items-center gap-2 rounded-full px-3.5 focus-within:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_4px_rgb(111_157_255/0.22)] max-sm:basis-full">
      <IconSearch size={14} className="shrink-0 text-text-3" />
      <input
        type="search"
        data-own-size
        aria-label="Verlauf durchsuchen"
        maxLength={160}
        value={text}
        placeholder="Suchen …"
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter") send(text.trim() || undefined);
        }}
        className="min-w-0 flex-1 bg-transparent text-body text-text outline-none placeholder:text-text-3 max-sm:text-[16px]"
      />
    </label>
  );
}

function Verlauf() {
  const { von, agents = false, projekt, suche, vorwoche } = Route.useSearch();
  const { list } = useProjects();
  const navigate = useNavigate({ from: Route.fullPath });
  const setSearch = useCallback(
    (next: string | undefined) =>
      void navigate({
        search: (previous) => ({ ...previous, suche: next }),
        replace: true,
      }),
    [navigate],
  );
  return (
    <PageColumn>
      <PageHeader
        title="Verlauf"
        meta="Wer hat was geändert. Der Pfeil rechts nimmt es zurück."
      />
      <div className="mb-6 flex flex-wrap items-center gap-2">
        <SearchField value={suche} onChange={setSearch} />
        <select
          aria-label="Zeitraum"
          value={vorwoche ? "w" : ""}
          className="select-capsule"
          onChange={(e) => {
            const w = e.target.value === "w";
            void navigate({
              search: (p) => ({ ...p, vorwoche: w || undefined }),
              replace: true,
            });
          }}
        >
          <option value="">Alle Zeit</option>
          <option value="w">Letzte Woche</option>
        </select>
        <select
          aria-label="Nach Projekt filtern"
          value={projekt ?? ""}
          className="select-capsule max-w-full"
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
      </div>
      <HistoryFeed
        query={suche}
        lastWeek={vorwoche}
        actor={von}
        agentsOnly={agents}
        project={projekt}
      />
    </PageColumn>
  );
}
