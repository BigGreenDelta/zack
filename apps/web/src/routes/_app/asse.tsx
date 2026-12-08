import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link } from "@tanstack/react-router";
import { AssetDetailSheet } from "../../asse/AssetDetail";
import { AssetsList } from "../../asse/AssetsList";
import { PortfolioMap } from "../../asse/Map";
import { Overview } from "../../asse/Overview";
import { RoutinesPage } from "../../asse/Routines";
import { WinCapture, WinWall } from "../../asse/Wins";
import { opQuery } from "../../lib/api";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { Button } from "../../ui/Button";
import { IconPlus } from "../../ui/icons";
import "../../asse/asse.css";

const tabs = [
  ["ueberblick", "Überblick"],
  ["produkte", "Produkte"],
  ["kontakte", "Kontakte"],
  ["hebel", "Hebel"],
  ["erfolge", "Erfolge"],
  ["karte", "Karte"],
] as const;
type Tab = (typeof tabs)[number][0] | "routinen";
type Search = { tab?: Tab; ass?: string; erfolg?: string; neu?: boolean };
const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i;

export const Route = createFileRoute("/_app/asse")({
  validateSearch: ({
    tab,
    ass,
    erfolg,
    neu,
  }: Record<string, unknown>): Search => ({
    tab: tab === "routinen" ? tab : tabs.find(([key]) => key === tab)?.[0],
    ass: typeof ass === "string" && uuid.test(ass) ? ass : undefined,
    erfolg:
      typeof erfolg === "string" && uuid.test(erfolg) ? erfolg : undefined,
    neu: neu === true ? true : undefined,
  }),
  head: () => ({ meta: [{ title: "Asse · Zack" }] }),
  component: PortfolioPage,
});

function PortfolioPage() {
  const { tab = "ueberblick", ass, erfolg, neu, t } = Route.useSearch();
  const navigate = Route.useNavigate();
  const { data: map } = useQuery(opQuery("asset.map", {}));
  const select = (ass?: string) =>
    void navigate({
      search: (previous) => ({ ...previous, ass, t: undefined }),
      resetScroll: false,
    });
  const capture = (open: boolean) =>
    void navigate({
      search: (previous) => ({ ...previous, neu: open || undefined }),
      replace: !open,
      resetScroll: false,
    });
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
                onClick={() => capture(true)}
              >
                Erfolg festhalten
              </Button>
            )
          }
        />
        <nav className="asse-tabs" aria-label="Asse">
          {tabs.map(([key, label]) => (
            <Link
              key={key}
              to="/asse"
              search={{ tab: key === "ueberblick" ? undefined : key }}
              data-selected={active === key ? "" : undefined}
              activeOptions={{ exact: true, includeSearch: false }}
              activeProps={{
                "aria-current": active === key ? "page" : undefined,
              }}
            >
              {label}
            </Link>
          ))}
        </nav>
        <div className="asse-content">
          {tab === "ueberblick" && (
            <Overview
              open={select}
              capture={() => capture(true)}
              openTask={openTask}
            />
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
            <WinWall focus={erfolg} map={map} capture={() => capture(true)} />
          )}
          {tab === "karte" && <PortfolioMap map={map} open={select} />}
          {tab === "routinen" && <RoutinesPage openTask={openTask} />}
        </div>
        <AssetDetailSheet
          id={t ? undefined : ass}
          close={() => select()}
          open={select}
          map={map}
          openTask={openTask}
        />
        <WinCapture open={!!neu} close={() => capture(false)} />
      </div>
    </PageColumn>
  );
}
