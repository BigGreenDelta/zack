import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { EmptyState } from "../ui/EmptyState";
import { toast } from "../ui/Toast";
import { MemoryPeriods } from "./MemoryPeriods";
import { parseTime } from "./model";

export function MemoryArchive() {
  const client = useQueryClient();
  const { hue } = useProjects();
  const [busy, setBusy] = useState<string | null>(null);

  const projectsQuery = useQuery(
    opQuery("project.list", { dormant: true, archived: true }),
  );
  const docsQuery = useQuery(
    opQuery("doc.list", {
      faded: true,
      archived: true,
      drafts: true,
      limit: 200,
    }),
  );

  const dormantProjects = (projectsQuery.data ?? []).filter(
    (p) => p.dormantAt && !p.archivedAt,
  );
  const archivedProjects = (projectsQuery.data ?? []).filter(
    (p) => p.archivedAt,
  );
  const fadedOrStaleDocs = (docsQuery.data ?? []).filter(
    (d) => d.faded || d.stale || d.archivedAt || d.draft,
  );

  const refresh = () => {
    void client.invalidateQueries({ queryKey: opKey("project.list") });
    void client.invalidateQueries({ queryKey: opKey("doc.list") });
    void client.invalidateQueries({ queryKey: opKey("inbox.list") });
  };

  const run = async (key: string, fn: () => Promise<unknown>, msg: string) => {
    setBusy(key);
    try {
      await fn();
      toast(msg);
      refresh();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  };

  if (
    !projectsQuery.isLoading &&
    !docsQuery.isLoading &&
    dormantProjects.length === 0 &&
    archivedProjects.length === 0 &&
    fadedOrStaleDocs.length === 0
  ) {
    return (
      <EmptyState>
        Gerade ruht nichts und keine Seite ist verblasst oder archiviert.
      </EmptyState>
    );
  }

  return (
    <div className="flex flex-col gap-8">
      {/* Dormant projects */}
      <section aria-labelledby="dormant-projects">
        <div className="flex flex-col gap-0.5 pb-2.5 sm:flex-row sm:items-baseline sm:justify-between sm:gap-2">
          <h2
            id="dormant-projects"
            className="text-eyebrow font-semibold text-text-2"
          >
            Ruhende Projekte ({dormantProjects.length})
          </h2>
          <span className="text-[12.5px] text-text-3">
            Automatisch still nach Inaktivität · ein Klick weckt auf
          </span>
        </div>

        {dormantProjects.length === 0 ? (
          <p className="text-meta text-text-3">Keine ruhenden Projekte.</p>
        ) : (
          <ul className="space-y-2.5">
            {dormantProjects.map((project) => (
              <li
                key={project.id}
                className="glass-tile flex flex-col gap-2.5 rounded-[16px] border border-line px-4 py-3 sm:flex-row sm:items-center sm:gap-3"
              >
                <div className="flex min-w-0 flex-1 items-center gap-3">
                  <Bead hue={hue(project.slug)} />
                  <div className="min-w-0 flex-1">
                    <Link
                      to="/projekte/$slug"
                      params={{ slug: project.slug }}
                      className="block truncate text-title font-semibold text-text hover-fine:underline"
                    >
                      {project.name}
                    </Link>
                    <p className="text-meta text-text-2">
                      Ruhend seit{" "}
                      {project.dormantAt
                        ? timeAgo(project.dormantAt)
                        : "einiger Zeit"}
                      {project.statusText ? ` · ${project.statusText}` : ""}
                    </p>
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <Chip>Ruhend</Chip>
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={busy !== null}
                    onClick={() =>
                      void run(
                        `wake:${project.slug}`,
                        () => op("project.restore", { slug: project.slug }),
                        `${project.name} wieder aufgeweckt.`,
                      )
                    }
                  >
                    Aufwecken
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* Faded, stale, draft and archived wiki pages */}
      <section aria-labelledby="faded-docs">
        <div className="flex flex-col gap-0.5 pb-2.5 sm:flex-row sm:items-baseline sm:justify-between sm:gap-2">
          <h2
            id="faded-docs"
            className="text-eyebrow font-semibold text-text-2"
          >
            Verblasste, veraltete & archivierte Seiten (
            {fadedOrStaleDocs.length})
          </h2>
          <span className="text-[12.5px] text-text-3">
            Nichts wird gelöscht — bleibt über die Suche erreichbar
          </span>
        </div>

        {fadedOrStaleDocs.length === 0 ? (
          <p className="text-meta text-text-3">
            Alle Wiki-Seiten sind aktuell.
          </p>
        ) : (
          <ul className="space-y-2.5">
            {fadedOrStaleDocs.map((doc) => (
              <li
                key={doc.id}
                className="glass-tile flex flex-col gap-2.5 rounded-[16px] border border-line px-4 py-3 sm:flex-row sm:items-center sm:gap-3"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <Link
                      to="/wiki/$slug"
                      params={{ slug: doc.slug }}
                      className="truncate text-title font-semibold text-text hover-fine:underline"
                    >
                      {doc.title}
                    </Link>
                    {doc.draft && <Chip tone="draft">Entwurf</Chip>}
                    {doc.archivedAt && <Chip>Archiviert</Chip>}
                    {!doc.archivedAt && doc.faded && (
                      <Chip tone="warn">Ausgeblendet</Chip>
                    )}
                    {!doc.archivedAt && !doc.faded && doc.stale && (
                      <Chip tone="warn">Prüfen</Chip>
                    )}
                  </div>
                  <p className="mt-0.5 text-meta text-text-2">
                    {doc.project ?? "Allgemein"} · zuletzt geändert{" "}
                    {timeAgo(new Date(parseTime(doc.updatedAt)).toISOString())}
                  </p>
                </div>

                <div className="flex shrink-0 flex-wrap gap-1.5">
                  {doc.draft ? (
                    <>
                      <Button
                        size="sm"
                        variant="primary"
                        disabled={busy !== null}
                        onClick={() =>
                          void run(
                            `approve:${doc.slug}`,
                            () => op("doc.verify", { slug: doc.slug }),
                            "Seite freigegeben.",
                          )
                        }
                      >
                        Freigeben
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busy !== null}
                        onClick={() =>
                          void run(
                            `reject:${doc.slug}`,
                            () => op("doc.archive", { slug: doc.slug }),
                            "Entwurf verworfen.",
                          )
                        }
                      >
                        Verwerfen
                      </Button>
                    </>
                  ) : doc.archivedAt ? (
                    <Button
                      size="sm"
                      variant="primary"
                      disabled={busy !== null}
                      onClick={() =>
                        void run(
                          `restore:${doc.slug}`,
                          () => op("doc.restore", { slug: doc.slug }),
                          "Seite wiederhergestellt.",
                        )
                      }
                    >
                      Wiederherstellen
                    </Button>
                  ) : (
                    <Button
                      size="sm"
                      variant="primary"
                      disabled={busy !== null}
                      onClick={() =>
                        void run(
                          `verify:${doc.slug}`,
                          () => op("doc.verify", { slug: doc.slug }),
                          doc.faded
                            ? "Wieder eingeblendet."
                            : "Stand bestätigt.",
                        )
                      }
                    >
                      {doc.faded ? "Wieder einblenden" : "Stimmt noch"}
                    </Button>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>

      {archivedProjects.length > 0 && (
        <section aria-labelledby="archived-projects">
          <h2
            id="archived-projects"
            className="pb-2.5 text-eyebrow font-semibold text-text-2"
          >
            Archivierte Projekte ({archivedProjects.length})
          </h2>
          <ul className="space-y-2">
            {archivedProjects.map((project) => (
              <li
                key={project.id}
                className="flex flex-wrap items-center gap-3 rounded-[14px] border border-line bg-fill-1 px-4 py-2.5"
              >
                <Bead hue={hue(project.slug)} />
                <Link
                  to="/projekte/$slug"
                  params={{ slug: project.slug }}
                  className="min-w-0 flex-1 truncate text-meta font-medium text-text hover-fine:underline"
                >
                  {project.name}
                </Link>
                <Chip>Archiviert</Chip>
              </li>
            ))}
          </ul>
        </section>
      )}
      <MemoryPeriods />
    </div>
  );
}
