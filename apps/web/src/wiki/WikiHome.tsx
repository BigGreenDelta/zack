import { Link, useNavigate } from "@tanstack/react-router";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { useActors, useProjects } from "../shell/data";
import type { MemoryView } from "../shell/views";
import { timeAgo } from "../tasks/model";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { EmptyState } from "../ui/EmptyState";
import { IconPin, IconPlus, IconSearch, IconWiki } from "../ui/icons";
import { useWikiActions } from "./actions";
import { SearchResults, useSections } from "./DocTree";
import { MemoryViewPage } from "./MemoryViews";
import { type DocItem, parseTime } from "./model";

const sectionTitle =
  "mb-1 border-b border-line pb-2 text-[12.5px] font-medium text-text-3";

function Edited({ doc }: { doc: DocItem }) {
  const language = useLanguage();
  const { byHandle } = useActors();
  const editor = doc.editor ? byHandle.get(doc.editor) : undefined;
  return (
    <span className="flex min-w-0 items-center gap-1 text-meta text-text-3">
      {editor && (
        <span
          className={cx(
            "truncate",
            editor.kind === "agent" && "font-mono text-[12.5px]",
          )}
        >
          {editor.kind === "agent" ? editor.handle : editor.name}
        </span>
      )}
      {editor && <span aria-hidden="true">·</span>}
      <span suppressHydrationWarning className="shrink-0">
        {timeAgo(
          new Date(parseTime(doc.updatedAt)).toISOString(),
          undefined,
          language,
        )}
      </span>
    </span>
  );
}

/**
 * `/wiki`: where to start. Angeheftet, Zuletzt bearbeitet (with who and
 * when) and the top pages of every project; never an empty screen.
 */
export function WikiHome({
  requested,
  treeButton,
  view,
}: {
  requested: boolean;
  treeButton?: ReactNode;
  /** One of the quiet views behind the tree instead of the start page. */
  view?: MemoryView;
}) {
  const t = useT();
  const navigate = useNavigate({ from: "/wiki/" });
  const actions = useWikiActions();
  const { docs } = useSections();
  const { bySlug } = useProjects();
  const [query, setQuery] = useState("");
  const started = useRef(false);

  // "Neue Seite im Wiki" from the command palette.
  useEffect(() => {
    if (!requested || started.current) return;
    started.current = true;
    void navigate({
      search: (previous) => ({ ...previous, neu: undefined }),
      replace: true,
    }).then(() => actions.create());
  }, [requested, navigate, actions]);

  const pinned = useMemo(
    () =>
      docs
        .filter((doc) => doc.pinnedAt)
        .sort((a, b) => (a.pinnedAt ?? "").localeCompare(b.pinnedAt ?? "")),
    [docs],
  );
  const recent = useMemo(
    () =>
      [...docs]
        .sort((a, b) => parseTime(b.updatedAt) - parseTime(a.updatedAt))
        .slice(0, 8),
    [docs],
  );
  const projectName = (slug: string | null) =>
    (slug && bySlug.get(slug)?.name) || t("webWiki.allgemein");

  const row =
    "group -mx-2 flex min-h-10 items-center gap-3 rounded-[6px] px-2 py-1.5 outline-none transition-colors duration-100 hover-fine:bg-fill-1 focus-visible:outline-solid max-sm:min-h-12";

  return (
    <div className="mx-auto w-full max-w-[836px] px-6 pt-8 pb-28 sm:px-12 sm:pt-12">
      <header className="flex flex-wrap items-center gap-x-4 gap-y-3 pb-2">
        <h1 className="min-w-0 flex-1 text-[30px] leading-[1.15] font-bold tracking-[-0.025em] text-text sm:text-[36px]">
          {t("areas.wikiName")}
        </h1>
        <div className="flex shrink-0 items-center gap-1.5">
          {/* An empty wiki offers "Erste Seite anlegen" instead. */}
          {docs.length > 0 && (
            <Button
              variant="primary"
              icon={<IconPlus />}
              shortcut="wiki.new"
              onClick={() => void actions.create()}
              className="max-sm:[&_kbd]:hidden"
            >
              {t("webWiki.neueSeite")}
            </Button>
          )}
          {treeButton}
        </div>
      </header>
      <p className="pb-8 text-meta text-text-3">
        {t("webWiki.pageCount", { count: docs.length })}
      </p>
      <label className="group/search mb-8 flex h-10 items-center gap-2.5 rounded-[8px] bg-fill-1 px-3 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] transition-shadow duration-150 focus-within:shadow-[inset_0_0_0_1.5px_var(--color-strom)] min-[1200px]:hidden">
        <IconSearch size={15} className="shrink-0" />
        <input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") setQuery("");
          }}
          type="search"
          enterKeyHint="search"
          placeholder={t("webWiki.seitenSuchen")}
          aria-label={t("webWiki.seitenSuchen")}
          className="min-w-0 flex-1 bg-transparent text-base text-text outline-none placeholder:text-text-3"
        />
      </label>
      {view ? (
        <MemoryViewPage view={view} />
      ) : query.trim() ? (
        <div className="-mx-3 flex min-h-[40vh] flex-col">
          <SearchResults query={query.trim()} onNavigate={() => setQuery("")} />
        </div>
      ) : docs.length === 0 ? (
        <EmptyState
          action={
            <Button
              variant="primary"
              icon={<IconPlus />}
              onClick={() => void actions.create()}
            >
              {t("webWiki.ersteSeiteAnlegen")}
            </Button>
          }
        >
          {t("webWiki.hierSammeltIhrWas")}
        </EmptyState>
      ) : (
        <div className="flex flex-col gap-10">
          {pinned.length > 0 && (
            <section aria-labelledby="wiki-pinned">
              <h2 id="wiki-pinned" className={sectionTitle}>
                {t("webWiki.angeheftet")}
              </h2>
              <ul className="flex flex-col">
                {pinned.map((doc) => (
                  <li key={doc.id}>
                    <Link
                      to="/wiki/$slug"
                      params={{ slug: doc.slug }}
                      className={row}
                    >
                      <IconPin
                        size={14}
                        aria-hidden="true"
                        className="shrink-0 text-text-3"
                      />
                      <span className="min-w-0 flex-1 truncate text-[15px] text-text">
                        {doc.title}
                      </span>
                      <span className="max-w-[40%] shrink-0 truncate text-meta text-text-3">
                        {projectName(doc.project)}
                      </span>
                    </Link>
                  </li>
                ))}
              </ul>
            </section>
          )}

          <section aria-labelledby="wiki-recent">
            <h2 id="wiki-recent" className={sectionTitle}>
              {t("webWiki.zuletztBearbeitet")}
            </h2>
            <ul className="flex flex-col">
              {recent.map((doc) => (
                <li key={doc.id}>
                  <Link
                    to="/wiki/$slug"
                    params={{ slug: doc.slug }}
                    className={cx(row, "max-sm:flex-wrap max-sm:gap-y-0.5")}
                  >
                    <IconWiki
                      size={14}
                      aria-hidden="true"
                      className="shrink-0 text-text-3"
                    />
                    <span className="flex min-w-0 flex-1 items-center gap-2">
                      <span className="truncate text-[15px] text-text">
                        {doc.title}
                      </span>
                      {doc.kind === "playbook" && (
                        <span className="shrink-0 text-meta text-text-3">
                          {t("webWiki.playbook")}
                        </span>
                      )}
                      {doc.stale && (
                        <span className="shrink-0 text-meta font-medium text-bernstein">
                          {t("webWiki.pruefen")}
                        </span>
                      )}
                    </span>
                    <span className="flex shrink-0 items-center gap-1.5 text-meta text-text-3 max-sm:w-full max-sm:pl-[26px]">
                      <span className="max-w-[160px] truncate">
                        {projectName(doc.project)}
                      </span>
                      <span aria-hidden="true">·</span>
                      <Edited doc={doc} />
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          </section>
        </div>
      )}
    </div>
  );
}
