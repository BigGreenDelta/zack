import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useRef } from "react";
import { ArchiveView } from "../../ideas/ArchiveView";
import { ExperimentsView } from "../../ideas/ExperimentsView";
import { MatrixView } from "../../ideas/MatrixView";
import {
  type IdeaView,
  ideasForView,
  ideaViewLabel,
  ideaViews,
} from "../../ideas/model";
import { PipelineView } from "../../ideas/PipelineView";
import { PlaybooksView } from "../../ideas/PlaybooksView";
import { openQuickIdea } from "../../ideas/QuickIdeaDialog";
import {
  experimentsListQuery,
  ideasListQuery,
  playbooksListQuery,
  roundStatusQuery,
  useExperiments,
  useIdeas,
  usePlaybooks,
} from "../../ideas/queries";
import { WandView } from "../../ideas/WandView";
import { useShortcut } from "../../keyboard/registry";
import { PageColumn, PageHeader } from "../../shell/PageHeader";

type IdeenSearch = { ansicht?: IdeaView };

export const Route = createFileRoute("/_app/ideen/")({
  validateSearch: (search: Record<string, unknown>): IdeenSearch => ({
    ansicht: ideaViews.find((v) => v === search.ansicht),
  }),
  loader: async ({ context: { queryClient } }) => {
    await Promise.all([
      queryClient.query(ideasListQuery({ limit: 200 })),
      queryClient.query(ideasListQuery({ archived: true, limit: 200 })),
      queryClient.query(experimentsListQuery({ limit: 100 })),
      queryClient.query(playbooksListQuery({})),
      queryClient.query(roundStatusQuery),
    ]);
  },
  head: () => ({ meta: [{ title: "Ideen · Zack" }] }),
  component: IdeenPage,
});

function IdeenPage() {
  const { ansicht = "wand" } = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  const captureRef = useRef<HTMLInputElement>(null);

  const { data: ideas = [] } = useIdeas({ limit: 200 });
  const { data: allIdeas = ideas } = useIdeas({ archived: true, limit: 200 });
  const { data: experiments = [] } = useExperiments({ limit: 100 });
  const { data: playbooks = [] } = usePlaybooks({});

  const activeCount = ideas.filter(
    (i) =>
      i.stage === "funke" || i.stage === "auswahl" || i.stage === "validierung",
  ).length;
  const runningExpCount = experiments.filter(
    (e) => e.state === "laeuft",
  ).length;

  const setView = (next: IdeaView) =>
    void navigate({
      search: () => (next === "wand" ? {} : { ansicht: next }),
      replace: true,
      resetScroll: false,
    });

  useShortcut("idea.new", () => {
    if (ansicht === "wand" && captureRef.current) {
      captureRef.current.focus();
      captureRef.current.scrollIntoView({
        block: "center",
        behavior: "smooth",
      });
    } else {
      openQuickIdea();
    }
  });

  return (
    <PageColumn wide>
      <PageHeader
        title="Ideen"
        meta={
          <span className="tabular">
            {activeCount} aktiv · {runningExpCount}{" "}
            {runningExpCount === 1
              ? "laufendes Experiment"
              : "laufende Experimente"}{" "}
            · {ideas.length} gesamt
          </span>
        }
        actions={
          <div className="no-scrollbar max-w-full overflow-x-auto">
            <fieldset className="segmented min-w-max">
              <legend className="sr-only">Ansicht</legend>
              {ideaViews.map((view) => (
                <button
                  key={view}
                  type="button"
                  aria-pressed={view === ansicht}
                  onClick={() => setView(view)}
                  className="segment outline-none focus-visible:outline-solid max-sm:px-3"
                >
                  {ideaViewLabel[view]}
                </button>
              ))}
            </fieldset>
          </div>
        }
      />

      {ansicht === "wand" && (
        <WandView ideas={ideas} allIdeas={allIdeas} captureRef={captureRef} />
      )}
      {ansicht === "pipeline" && (
        <PipelineView ideas={ideas} onNewIdea={openQuickIdea} />
      )}
      {ansicht === "matrix" && (
        <MatrixView ideas={ideas} onNewIdea={openQuickIdea} />
      )}
      {ansicht === "experimente" && (
        <ExperimentsView
          experiments={experiments}
          onGoWand={() => setView("wand")}
        />
      )}
      {ansicht === "archiv" && (
        <ArchiveView
          ideas={ideasForView("archiv", ideas, allIdeas)}
          onNewIdea={openQuickIdea}
        />
      )}
      {ansicht === "vorlagen" && <PlaybooksView playbooks={playbooks} />}
    </PageColumn>
  );
}
