import { Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useMemo } from "react";
import { useProjects } from "../shell/data";
import { PageHeader } from "../shell/PageHeader";
import { timeAgo } from "../tasks/model";
import { Button } from "../ui/Button";
import { EmptyState } from "../ui/EmptyState";
import { IconPlus } from "../ui/icons";
import { DocTree, useSections } from "./DocTree";
import { requestNewDoc, useWide } from "./layout-state";
import { parseTime } from "./model";

/** `/wiki`: recently changed documents next to the tree; the tree itself on phones. */
export function WikiHome({ requested }: { requested: boolean }) {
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
  const { bySlug } = useProjects();
  const wide = useWide();
  const recent = useMemo(
    () =>
      [...docs]
        .sort((a, b) => parseTime(b.updatedAt) - parseTime(a.updatedAt))
        .slice(0, 12),
    [docs],
  );
  return (
    <div className="mx-auto w-full max-w-[824px] px-4 pb-24 sm:px-8">
      <PageHeader
        title="Wiki"
        meta={docs.length === 1 ? "1 Dokument" : `${docs.length} Dokumente`}
        actions={
          <Button
            icon={<IconPlus />}
            shortcut="wiki.new"
            onClick={requestNewDoc}
          >
            Neues Dokument
          </Button>
        }
      />
      {!wide ? (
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
            className="px-3.5 pb-1 text-eyebrow font-medium text-text-3 uppercase"
          >
            Zuletzt geändert
          </h2>
          <ul className="flex flex-col">
            {recent.map((doc) => (
              <li key={doc.id}>
                <Link
                  to="/wiki/$slug"
                  params={{ slug: doc.slug }}
                  className="press flex min-h-14 flex-col justify-center rounded-card px-3.5 py-2 outline-none transition-colors duration-150 hover-fine:bg-white/[0.025] focus-visible:ring-2 focus-visible:ring-chrome/50"
                >
                  <span className="truncate text-body font-medium text-text">
                    {doc.title}
                  </span>
                  <span className="truncate text-meta text-text-2">
                    {(doc.project && bySlug.get(doc.project)?.name) ||
                      "Allgemein"}
                    <span className="px-1.5 text-text-3">·</span>
                    <span suppressHydrationWarning>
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
