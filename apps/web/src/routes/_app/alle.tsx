import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useEffect, useState } from "react";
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

/** The chosen view, remembered per user in this browser. */
function useStoredView(handle: string, requested?: AlleView) {
  const key = `zack.alle.view.${handle}`;
  const [id, setId] = useState<string>(views[0].id);
  useEffect(() => {
    try {
      const stored = localStorage.getItem(key);
      if (requested) localStorage.setItem(key, requested);
      setId(viewById(requested ?? stored).id);
    } catch {
      // Storage may be blocked; the default view is fine.
    }
  }, [key, requested]);
  const choose = (next: string) => {
    setId(next);
    try {
      localStorage.setItem(key, next);
    } catch {
      // Not remembered this time.
    }
  };
  return [viewById(requested ?? id), choose] as const;
}

function Alle() {
  const { ansicht, ...search } = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  const me = useMe();
  const [view, setView] = useStoredView(me.handle, ansicht);
  const chooseView = (id: string) => {
    setView(id);
    if (ansicht)
      void navigate({
        search: (previous) => ({ ...previous, ansicht: undefined }),
        replace: true,
        resetScroll: false,
      });
  };
  const filter = toTaskFilter(
    view.ownsStatus ? { ...search, status: undefined } : search,
  );
  const count = useTasks(filter).tasks.length;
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
  onChange: (id: string) => void;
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
