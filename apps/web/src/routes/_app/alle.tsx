import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { useGraphSize } from "../../graph/TaskGraph";
import { type AlleView, alleViews } from "../../keyboard/shortcuts";
import { opQuery } from "../../lib/api";
import { useMe } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useTasks } from "../../tasks/queries";
import { IconCheck, IconChevron } from "../../ui/icons";
import { Menu } from "../../ui/Menu";
import { FilterBar } from "../../views/FilterBar";
import {
  type AlleSearch,
  parseAlleSearch,
  toTaskFilter,
} from "../../views/filters";
import { viewById, views } from "../../views/registry";

/** Exported for page-budget tests: /alle uses one view menu, zero page tabs. */
export const alleTabs = [] as const;
export { views as alleViewOptions };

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
  const listed = useTasks(
    view.statuses ? { ...filter, statuses: [...view.statuses] } : filter,
  ).tasks.length;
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
  const fullWidth = view.id === "board" || view.id === "table";
  const content = (
    <>
      <PageHeader
        title="Alle"
        meta={
          <span className="tabular">
            {count} {count === 1 ? "Aufgabe" : "Aufgaben"}
            {view.id === "board" && " offen"}
            {view.id === "graph" && " im Graph"}
          </span>
        }
        actions={
          <Menu
            align="end"
            label="Ansicht wechseln"
            trigger={
              <button
                type="button"
                aria-label={`Ansicht: ${view.label}`}
                className="press flex h-9 shrink-0 items-center gap-1.5 rounded-full bg-fill-2 pr-3 pl-3.5 text-meta font-semibold text-text shadow-[inset_0_0_0_1px_var(--color-line),inset_0_1px_0_rgb(255_255_255/0.1)] outline-none transition-[background-color,transform] duration-150 ease-out hover-fine:bg-fill-3 focus-visible:outline-solid max-sm:h-11 max-sm:pr-3.5 max-sm:pl-4 pointer-coarse:h-11"
              >
                <span>{view.label}</span>
                <IconChevron
                  size={12}
                  className="shrink-0 rotate-90 opacity-65"
                />
              </button>
            }
            items={views.map((item) => ({
              label: item.label,
              icon:
                item.id === view.id ? (
                  <IconCheck size={14} />
                ) : (
                  <span className="block size-3.5" aria-hidden="true" />
                ),
              onSelect: () => chooseView(item.id as AlleView),
            }))}
          />
        }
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
        empty={
          filtered
            ? "Nichts passt zu diesen Filtern."
            : "Keine offenen Aufgaben."
        }
        emptyHint={
          filtered ? undefined : "Hier steht jede offene Aufgabe des Teams."
        }
      />
    </>
  );

  if (fullWidth)
    return <div className="w-full px-[22px] pb-32 sm:px-8">{content}</div>;
  return <PageColumn wide={view.id === "graph"}>{content}</PageColumn>;
}
