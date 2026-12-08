import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { Button } from "../ui/Button";
import { EmptyState } from "../ui/EmptyState";
import { IconChevron, IconPlus } from "../ui/icons";
import { formatDay, number, refFor, shortTitle, stateByKind } from "./model";
import { AssetLabel, Heading, Rating, Trend } from "./Parts";
import { RoutineSummary } from "./Routines";
import { WinCard } from "./Wins";

export function Overview({
  open,
  capture,
  openTask,
}: {
  open: (id: string) => void;
  capture: () => void;
  openTask: (num: number) => void;
}) {
  const { data, isError } = useQuery(opQuery("asset.overview", {}));
  const { data: map } = useQuery(opQuery("asset.map", {}));
  const projects = useProjects();
  if (!data)
    return (
      <p className="asse-notice" role={isError ? "alert" : "status"}>
        {isError
          ? "Der Überblick konnte nicht geladen werden. Lade die Seite neu."
          : "Überblick wird geladen …"}
      </p>
    );
  const lead = data.pinnedWins[0] ?? data.latestWins[0];
  const supporting = [
    ...new Map(
      [...data.pinnedWins.slice(0, 2), ...data.latestWins].map((win) => [
        win.id,
        win,
      ]),
    ).values(),
  ].filter((win) => win.id !== lead?.id);
  const titleOf = (ref: string | null) =>
    map?.nodes.find(({ id }) => id === ref)?.title;
  return (
    <div className="asse-overview">
      <section className="asse-overview-wins">
        <Heading
          action={
            lead && (
              <Link
                className="asse-text-link"
                to="/asse"
                search={{ tab: "erfolge" }}
              >
                Alle Erfolge <IconChevron size={13} />
              </Link>
            )
          }
        >
          Was schon geklappt hat
        </Heading>
        {lead ? (
          <WinCard win={lead} hero belongs={titleOf(lead.of)} />
        ) : (
          <EmptyState
            className="glass-tile rounded-[26px]"
            action={
              <Button onClick={capture} icon={<IconPlus />}>
                Erfolg festhalten
              </Button>
            }
          >
            Halte den ersten Erfolg fest, auf den du später zurückblicken
            willst.
          </EmptyState>
        )}
        {!!supporting.length && (
          <div className="asse-supporting">
            {supporting.slice(0, 2).map((win) => (
              <WinCard key={win.id} win={win} belongs={titleOf(win.of)} />
            ))}
          </div>
        )}
      </section>
      <section className="asse-overview-products">
        <Heading
          action={
            <Link
              className="asse-text-link"
              to="/asse"
              search={{ tab: "produkte" }}
            >
              Produkte <IconChevron size={13} />
            </Link>
          }
        >
          Was wir gebaut haben
        </Heading>
        {data.products.length > 0 ? (
          <div className="asse-ledger glass-tile">
            {stateByKind.produkt.flatMap((status) => {
              const products = data.products.filter(
                (item) => item.status === status,
              );
              return products.length
                ? [
                    <div key={status} className="asse-ledger-group">
                      <AssetLabel asset={{ kind: "produkt", status }} />
                      {products.map((product) => {
                        // A product that is a project has one truth: the
                        // project's page and its Stand. The row leads there.
                        const project = product.project
                          ? projects.bySlug.get(product.project)
                          : undefined;
                        const line = project?.statusText ?? product.summary;
                        const inner = (
                          <>
                            <span>
                              <strong>{product.title}</strong>
                              {line && <small>{line}</small>}
                            </span>
                            {product.latest && (
                              <span className="asse-ledger-number">
                                <strong>
                                  {number.format(product.latest.value)}{" "}
                                  <Trend value={product.trend} />
                                </strong>
                                <small>{product.latest.label}</small>
                              </span>
                            )}
                          </>
                        );
                        return project ? (
                          <Link
                            key={product.id}
                            className="asse-ledger-row press"
                            to="/projekte/$slug"
                            params={{ slug: project.slug }}
                          >
                            {inner}
                          </Link>
                        ) : (
                          <button
                            key={product.id}
                            className="asse-ledger-row press"
                            type="button"
                            onClick={() => open(product.id)}
                          >
                            {inner}
                          </button>
                        );
                      })}
                    </div>,
                  ]
                : [];
            })}
          </div>
        ) : (
          <EmptyState
            className="glass-tile rounded-[26px]"
            action={
              <Link
                className="asse-text-link"
                to="/asse"
                search={{ tab: "produkte" }}
              >
                Erstes Produkt anlegen <IconChevron size={13} />
              </Link>
            }
          >
            Hier stehen deine Produkte und wiederverwendbaren Bausteine.
          </EmptyState>
        )}
      </section>
      <section className="asse-overview-routines">
        <Heading
          action={
            <Link
              className="asse-text-link"
              to="/asse"
              search={{ tab: "routinen" }}
            >
              Routinen <IconChevron size={13} />
            </Link>
          }
        >
          Was regelmäßig läuft
        </Heading>
        {data.routines.length ? (
          <div className="asse-routine-stack">
            {data.routines.map((routine) => (
              <RoutineSummary
                key={routine.id}
                routine={routine}
                openTask={openTask}
                compact
              />
            ))}
          </div>
        ) : (
          <EmptyState
            className="glass-tile rounded-[26px]"
            action={
              <Link
                className="asse-text-link"
                to="/asse"
                search={{ tab: "routinen" }}
              >
                Routine anlegen <IconChevron size={13} />
              </Link>
            }
          >
            Plane eine Aufgabe, die regelmäßig wiederkommen soll.
          </EmptyState>
        )}
      </section>
      <section className="asse-overview-contacts">
        <Heading
          action={
            <Link
              className="asse-text-link"
              to="/asse"
              search={{ tab: "kontakte" }}
            >
              Kontakte <IconChevron size={13} />
            </Link>
          }
        >
          Auf wen wir zählen
        </Heading>
        {data.contacts.length ? (
          <div className="asse-ledger glass-tile">
            {data.contacts.map((contact) => (
              <button
                key={contact.id}
                className="asse-contact-row press"
                type="button"
                onClick={() => open(contact.id)}
              >
                <span className="asse-initial" aria-hidden="true">
                  {shortTitle(contact.title)}
                </span>
                <span className="min-w-0 flex-1">
                  <strong>{contact.title}</strong>
                  <small>
                    {contact.useFor ||
                      contact.summary ||
                      (contact.lastContact
                        ? formatDay(contact.lastContact)
                        : null)}
                  </small>
                </span>
                <Rating label="Sicherheit" value={contact.confidence} />
              </button>
            ))}
          </div>
        ) : (
          <EmptyState
            className="glass-tile rounded-[26px]"
            action={
              <Link
                className="asse-text-link"
                to="/asse"
                search={{ tab: "kontakte" }}
              >
                Kontakt eintragen <IconChevron size={13} />
              </Link>
            }
          >
            Hier stehen die Leute, mit denen du etwas bewegen kannst.
          </EmptyState>
        )}
      </section>
    </div>
  );
}

export function ProjectAssets({ slug }: { slug: string }) {
  const { data } = useQuery(opQuery("asset.list", { project: slug }));
  if (!data?.length) return null;
  return (
    <div className="asse-project-assets">
      {data.map((asset) => (
        <ProjectAsset key={asset.id} id={asset.id} />
      ))}
    </div>
  );
}
function ProjectAsset({ id }: { id: string }) {
  const { data } = useQuery(opQuery("asset.get", { id }));
  const { data: wins } = useQuery(
    opQuery("win.list", {
      of: data?.project ? `project:${data.project.slug}` : refFor(id),
    }),
  );
  if (!data) return null;
  const latest = data.metrics[0];
  const newest = [data.wins[0], wins?.[0]]
    .filter((win) => win !== undefined)
    .sort((a, b) => b.at.localeCompare(a.at))[0];
  return (
    <Link
      className="asse-project-card glass-tile"
      data-metric={!!latest || undefined}
      to="/asse"
      search={{ tab: "produkte", ass: id }}
    >
      <span>
        <AssetLabel asset={data} />
        <strong>{data.title}</strong>
      </span>
      {latest && (
        <span>
          <strong>{number.format(latest.value)}</strong>
          <small>{latest.label}</small>
        </span>
      )}
      {newest && <span className="asse-project-win">{newest.sentence}</span>}
      <IconChevron size={16} />
    </Link>
  );
}
