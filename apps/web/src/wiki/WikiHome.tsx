import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useMemo } from "react";
import { opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { PageHeader } from "../shell/PageHeader";
import { timeAgo } from "../tasks/model";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { EmptyState } from "../ui/EmptyState";
import { IconPlus } from "../ui/icons";
import { DocTree, useSections } from "./DocTree";
import { ImportReview } from "./ImportReview";
import { requestNewDoc, useWide } from "./layout-state";
import { MemoryArchive } from "./MemoryArchive";
import { parseTime } from "./model";

export type WikiTab = "seiten" | "archiv" | "import";

/** `/wiki`: recently changed documents, archive/dormant wake-up, and batch import review. */
export function WikiHome({
  requested,
  tab = "seiten",
}: {
  requested: boolean;
  tab?: WikiTab;
}) {
  const navigate = useNavigate({ from: "/wiki/" });
  useEffect(() => {
    if (!requested) return;
    requestNewDoc();
    void navigate({
      search: (previous) => ({ ...previous, neu: undefined }),
      replace: true,
      resetScroll: false,
    });
  }, [requested, navigate]);

  const { docs } = useSections();
  const { bySlug, hue } = useProjects();
  const wide = useWide();
  const importsQuery = useQuery(opQuery("doc.import_list", { limit: 10 }));
  const pendingImports = (importsQuery.data ?? []).reduce(
    (sum, b) => sum + b.pendingTotal,
    0,
  );

  const recent = useMemo(
    () =>
      [...docs]
        .sort((a, b) => parseTime(b.updatedAt) - parseTime(a.updatedAt))
        .slice(0, 12),
    [docs],
  );

  const setTab = (next: WikiTab) => {
    void navigate({
      search: (previous) => ({
        ...previous,
        tab: next === "seiten" ? undefined : next,
      }),
      replace: true,
    });
  };

  return (
    <div className="mx-auto w-full max-w-[824px] px-[22px] pb-32 sm:px-8">
      <PageHeader
        title="Wiki"
        meta={docs.length === 1 ? "1 Dokument" : `${docs.length} Dokumente`}
        actions={
          <Button
            icon={<IconPlus />}
            shortcut="wiki.new"
            onClick={requestNewDoc}
            className="max-sm:[&_kbd]:hidden"
          >
            Neues Dokument
          </Button>
        }
      />

      <nav
        aria-label="Wiki-Bereiche"
        className="mb-5 flex flex-wrap items-center gap-1.5 border-b border-line pb-3"
      >
        {(
          [
            { id: "seiten", label: "Seiten" },
            { id: "archiv", label: "Archiv & Ruhend" },
            {
              id: "import",
              label:
                pendingImports > 0
                  ? `Import-Prüfung (${pendingImports})`
                  : "Import-Prüfung",
            },
          ] as const
        ).map((item) => (
          <button
            key={item.id}
            type="button"
            onClick={() => setTab(item.id)}
            aria-current={tab === item.id ? "page" : undefined}
            className={cx(
              "press h-9 rounded-full px-3.5 text-meta font-medium transition-colors outline-none focus-visible:outline-solid",
              tab === item.id
                ? "bg-fill-3 text-text shadow-[inset_0_0_0_1px_var(--color-line)]"
                : "text-text-2 hover-fine:bg-fill-1 hover-fine:text-text",
            )}
          >
            {item.label}
          </button>
        ))}
      </nav>

      {tab === "archiv" ? (
        <MemoryArchive />
      ) : tab === "import" ? (
        <ImportReview />
      ) : !wide ? (
        <div className="-mx-3 flex min-h-[60vh] flex-col">
          <DocTree />
        </div>
      ) : docs.length === 0 ? (
        <EmptyState
          action={
            <Button
              variant="primary"
              icon={<IconPlus />}
              onClick={requestNewDoc}
            >
              Erstes Dokument anlegen
            </Button>
          }
        >
          Noch keine Dokumente.
        </EmptyState>
      ) : (
        <section aria-labelledby="recent">
          <h2
            id="recent"
            className="pb-2.5 text-eyebrow font-semibold text-text-2"
          >
            Zuletzt geändert
          </h2>
          <ul className="grid gap-3 sm:grid-cols-2">
            {recent.map((doc) => (
              <li key={doc.id}>
                <Link
                  to="/wiki/$slug"
                  params={{ slug: doc.slug }}
                  className="glass-tile press flex min-h-[92px] flex-col justify-between gap-3 rounded-[18px] px-[18px] py-4 outline-none transition-[filter] duration-150 hover-fine:brightness-125 focus-visible:outline-solid"
                >
                  <span className="flex items-start justify-between gap-2">
                    <span className="line-clamp-2 text-title font-semibold text-balance text-text">
                      {doc.title}
                    </span>
                    {doc.kind === "playbook" && (
                      <Chip className="h-[22px] text-[11px]">Playbook</Chip>
                    )}
                    {doc.stale && (
                      <Chip tone="warn" className="h-[22px] text-[11px]">
                        Prüfen
                      </Chip>
                    )}
                  </span>
                  <span className="flex min-w-0 items-center gap-[7px] text-meta text-text-2">
                    <Bead hue={doc.project ? hue(doc.project) : "#dfe6f5"} />
                    <span className="truncate">
                      {(doc.project && bySlug.get(doc.project)?.name) ||
                        "Allgemein"}
                    </span>
                    <span
                      suppressHydrationWarning
                      className="ml-auto shrink-0 text-text-3"
                    >
                      {timeAgo(
                        new Date(parseTime(doc.updatedAt)).toISOString(),
                      )}
                    </span>
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
