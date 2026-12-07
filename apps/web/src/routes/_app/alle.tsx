import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { useGraphSize } from "../../graph/TaskGraph";
import { type AlleView, alleViews } from "../../keyboard/shortcuts";
import { opQuery } from "../../lib/api";
import { useMe } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useTasks } from "../../tasks/queries";
import { cx } from "../../ui/cx";
import { FilterBar } from "../../views/FilterBar";
import {
  type AlleSearch,
  parseAlleSearch,
  toTaskFilter,
} from "../../views/filters";
import { type ViewDef, viewById, views } from "../../views/registry";

export const Route = createFileRoute("/_app/alle")({
  validateSearch: (
    search: Record<string, unknown>,
  ): AlleSearch & { ansicht?: AlleView } => ({
    ...parseAlleSearch(search),
    ansicht: alleViews.find((view) => view === search.ansicht),
  }),
  loaderDeps: ({ search }) => parseAlleSearch(search),
  loader: ({ context: { queryClient }, deps }) =>
    queryClient.query(opQuery("task.list", toTaskFilter(deps))),
  head: () => ({ meta: [{ title: "Alle · Zack" }] }),
  component: Alle,
});

/**
 * The view: from the address when it names one, else the one remembered per
 * user in this browser. Any view but the list is put in the address, so a
 * shared link opens the same view.
 */
function useView(handle: string, requested?: AlleView) {
  const key = `zack.alle.view.${handle}`;
  const navigate = useNavigate({ from: Route.fullPath });
  const [stored, setStored] = useState<AlleView | null>(null);
  const remember = (view: AlleView) => {
    try {
      localStorage.setItem(key, view);
    } catch {
      // Storage may be blocked; not remembered this time.
    }
  };
  const show = (view: AlleView | undefined) =>
    void navigate({
      search: (previous) => ({
        ...previous,
        ansicht: view === views[0].id ? undefined : view,
      }),
      replace: true,
      resetScroll: false,
    });
  useEffect(() => {
    try {
      const value = localStorage.getItem(key);
      setStored(alleViews.find((view) => view === value) ?? views[0].id);
    } catch {
      setStored(views[0].id);
    }
  }, [key]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: remember what the address shows
  useEffect(() => {
    if (requested) remember(requested);
  }, [requested]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: only when the address names no view
  useEffect(() => {
    if (!requested && stored && stored !== views[0].id) show(stored);
  }, [requested, stored]);
  const choose = (next: AlleView) => {
    remember(next);
    setStored(next);
    show(next);
  };
  return [viewById(requested ?? stored), choose] as const;
}

function Alle() {
  const { ansicht, ...search } = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  const me = useMe();
  const [view, chooseView] = useView(me.handle, ansicht);
  const filter = toTaskFilter(
    view.ownsStatus ? { ...search, status: undefined } : search,
  );
  const listed = useTasks(filter).tasks.length;
  const graphed = useGraphSize(filter.project, view.id === "graph");
  const count = view.id === "graph" ? graphed : listed;
  const filtered = Object.keys(search).length > 0;

  const update = (patch: Partial<AlleSearch>) =>
    void navigate({
      search: (previous) => ({
        ...parseAlleSearch({ ...previous, ...patch }),
        ansicht,
      }),
      replace: true,
      resetScroll: false,
    });

  const View = view.component;
  return (
    <PageColumn wide>
      <PageHeader
        title="Alle"
        meta={
          <span className="tabular">
            {count} {count === 1 ? "Aufgabe" : "Aufgaben"}
            {view.id === "graph" && " im Graph"}
          </span>
        }
        actions={<ViewSwitch current={view} onChange={chooseView} />}
      />
      <div className="pb-5">
        <FilterBar
          search={search}
          onChange={update}
          showStatus={!view.ownsStatus}
        />
      </div>
      <View
        filter={filter}
        empty={filtered ? "Nichts passt zu diesen Filtern." : "Alles erledigt."}
      />
    </PageColumn>
  );
}

function ViewSwitch({
  current,
  onChange,
}: {
  current: ViewDef;
  onChange: (id: AlleView) => void;
}) {
  return (
    <fieldset className="flex h-8 min-w-0 items-center rounded-control border border-line p-0.5">
      <legend className="sr-only">Ansicht</legend>
      {views.map((view) => (
        <button
          key={view.id}
          type="button"
          aria-pressed={view.id === current.id}
          onClick={() => onChange(view.id)}
          className={cx(
            "press h-full rounded-[6px] px-2.5 text-meta outline-none transition-[background-color,color] duration-150 focus-visible:ring-2 focus-visible:ring-chrome/50",
            view.id === current.id
              ? "bg-white/[0.08] text-text"
              : "text-text-3 hover-fine:text-text-2",
          )}
        >
          {view.label}
        </button>
      ))}
    </fieldset>
  );
}
