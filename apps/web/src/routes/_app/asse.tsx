import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { AssetDetailSheet } from "../../asse/AssetDetail";
import { AssetsList } from "../../asse/AssetsList";
import { PortfolioMap } from "../../asse/Map";
import { Overview } from "../../asse/Overview";
import { RoutinesPage } from "../../asse/Routines";
import { WinWall } from "../../asse/Wins";
import { opQuery } from "../../lib/api";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useShell } from "../../shell/shell-state";
import { asseTabHint, terms } from "../../shell/terms";
import { areaViews } from "../../shell/views";
import { Button } from "../../ui/Button";
import { IconPlus } from "../../ui/icons";
import { ViewSwitcher } from "../../ui/ViewSwitcher";

const tabLabel = {
  ueberblick: "Überblick",
  produkte: "Produkte",
  kontakte: "Kontakte",
  hebel: "Hebel",
  erfolge: "Erfolge",
  karte: "Karte",
} as const;
type View = keyof typeof tabLabel;
const views: readonly View[] = [...areaViews.asse.tabs, ...areaViews.asse.more];
type Tab = View | "routinen";
type Search = { tab?: Tab; ass?: string; erfolg?: string };
const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i;

export const Route = createFileRoute("/_app/asse")({
  validateSearch: ({ tab, ass, erfolg }: Record<string, unknown>): Search => ({
    tab: tab === "routinen" ? tab : views.find((key) => key === tab),
    ass: typeof ass === "string" && uuid.test(ass) ? ass : undefined,
    erfolg:
      typeof erfolg === "string" && uuid.test(erfolg) ? erfolg : undefined,
  }),
  head: () => ({ meta: [{ title: "Asse · Zack" }] }),
  component: PortfolioPage,
});

function PortfolioPage() {
  const { tab = "ueberblick", ass, erfolg, t } = Route.useSearch();
  const navigate = Route.useNavigate();
  const { data: map, isError: mapError } = useQuery(opQuery("asset.map", {}));
  const select = (ass?: string) =>
    void navigate({
      search: (previous) => ({ ...previous, ass, t: undefined }),
      resetScroll: false,
    });
  const { setWinCaptureOpen } = useShell();
  const capture = () => setWinCaptureOpen(true);
  const openTask = (t: number) =>
    void navigate({
      search: (previous) => ({ ...previous, ass: undefined, t }),
      resetScroll: false,
    });
  const active = tab === "routinen" ? "hebel" : tab;
  return (
    <PageColumn wide>
      <div className="asse">
        <PageHeader
          title="Asse"
          actions={
            (tab === "ueberblick" || tab === "erfolge") && (
              <Button
                variant="primary"
                icon={<IconPlus />}
                className="min-h-10"
                onClick={capture}
              >
                Erfolg festhalten
              </Button>
            )
          }
          meta={terms.asse}
          tabs={
            <ViewSwitcher
              views={areaViews.asse}
              label="Asse"
              describe={(id) => ({
                label: tabLabel[id],
                hint: asseTabHint[id],
              })}
              value={active}
              onChange={(id) =>
                void navigate({
                  search: { tab: id === "ueberblick" ? undefined : id },
                  resetScroll: false,
                })
              }
            />
          }
        />
        <div className="asse-content">
          {tab === "ueberblick" && (
            <Overview open={select} capture={capture} openTask={openTask} />
          )}
          {tab === "produkte" && (
            <AssetsList key={tab} kind="produkt" open={select} />
          )}
          {tab === "kontakte" && (
            <AssetsList key={tab} kind="kontakt" open={select} />
          )}
          {tab === "hebel" && (
            <AssetsList key={tab} kind="hebel" open={select} />
          )}
          {tab === "erfolge" && (
            <WinWall focus={erfolg} map={map} capture={capture} />
          )}
          {tab === "karte" && (
            <PortfolioMap map={map} isError={mapError} open={select} />
          )}
          {tab === "routinen" && <RoutinesPage openTask={openTask} />}
        </div>
        <AssetDetailSheet
          id={t ? undefined : ass}
          close={() => select()}
          open={select}
          map={map}
          openTask={openTask}
        />
      </div>
    </PageColumn>
  );
}
