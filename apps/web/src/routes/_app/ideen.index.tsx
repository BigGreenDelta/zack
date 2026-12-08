import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useRef, useState } from "react";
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
  useRoundStatus,
} from "../../ideas/queries";
import { WandView } from "../../ideas/WandView";
import { useShortcut } from "../../keyboard/registry";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { ideaViewHint } from "../../shell/terms";
import { areaViews } from "../../shell/views";
import { ViewSwitcher } from "../../ui/ViewSwitcher";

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
  const [roundRequested, setRoundRequested] = useState(false);
  const { data: round } = useRoundStatus();
  const roundActive = Boolean(round && !round.closedAt);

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
        tabs={
          <ViewSwitcher
            views={areaViews.ideen}
            label="Ansicht"
            describe={(view) => ({
              // The page is called Ideen; its first view is the wall of them.
              label: view === "wand" ? "Ideen" : ideaViewLabel[view],
              hint: ideaViewHint[view],
            })}
            value={ansicht}
            onChange={setView}
            extraItems={
              roundActive
                ? []
                : [
                    {
                      label: "Abstimmung starten …",
                      onSelect: () => {
                        setView("wand");
                        setRoundRequested(true);
                      },
                    },
                  ]
            }
          />
        }
      />

      {ansicht === "wand" && (
        <WandView
          ideas={ideas}
          allIdeas={allIdeas}
          captureRef={captureRef}
          roundRequested={roundRequested}
          onRoundRequestHandled={() => setRoundRequested(false)}
        />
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
