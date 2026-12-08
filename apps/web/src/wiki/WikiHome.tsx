import { Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useMemo } from "react";
import { useProjects } from "../shell/data";
import { PageColumn, PageHeader } from "../shell/PageHeader";
import { timeAgo } from "../tasks/model";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { EmptyState } from "../ui/EmptyState";
import { IconPlus } from "../ui/icons";
import { useWikiActions } from "./actions";
import { DocTree, useSections } from "./DocTree";
import { requestNewDoc, useWide } from "./layout-state";
import { type MemoryView, MemoryViewPage } from "./MemoryViews";
import { parseTime } from "./model";

/** `/wiki`: recently changed documents, or one of the quiet views behind the tree. */
export function WikiHome({
  requested,
  view,
}: {
  requested: boolean;
  view?: MemoryView;
}) {
  const navigate = useNavigate({ from: "/wiki/" });
  const wide = useWide();
  const actions = useWikiActions();
  /** A new page right away, its title ready to type over. */
  const createNow = () =>
    void actions.create({ title: "Neues Dokument", focus: "title" });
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
  const recent = useMemo(
    () =>
      [...docs]
        .sort((a, b) => parseTime(b.updatedAt) - parseTime(a.updatedAt))
        .slice(0, 12),
    [docs],
  );

  return (
    <PageColumn>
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

      {view ? (
        <MemoryViewPage view={view} />
      ) : !wide ? (
        <div className="-mx-3 flex min-h-[60vh] flex-col">
          <DocTree />
        </div>
      ) : docs.length === 0 ? (
        <EmptyState
          action={
            <Button variant="primary" icon={<IconPlus />} onClick={createNow}>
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
    </PageColumn>
  );
}
