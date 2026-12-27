import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useMemo } from "react";
import { useLanguage, useT } from "../../i18n";
import { errorText } from "../../lib/api";
import { StoredText } from "../../markdown/StoredText";
import { when } from "../../meetings/parts";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { EmptyState } from "../../ui/EmptyState";
import { IconWiki } from "../../ui/icons";
import { sourceQuery, stateKey, textQuery } from "./queries";
import { textParts } from "./text";

/** One stored chat: its note and state, where its knowledge went, every word of it. */
export function SavedPage({
  id,
  treeButton,
}: {
  id: string;
  treeButton?: ReactNode;
}) {
  const t = useT();
  const language = useLanguage();
  const { data: source, error } = useQuery({
    ...sourceQuery(id),
    refetchInterval: ({ state }) =>
      ["waiting", "sorting"].includes(state.data?.saved?.state ?? "")
        ? 15_000
        : false,
  });
  if (!source)
    return (
      <PageColumn>
        <PageHeader title={t("saved.title")} actions={treeButton} />
        {error && <EmptyState>{t("saved.missing")}</EmptyState>}
      </PageColumn>
    );
  const { saved, pages } = source;
  return (
    <PageColumn>
      <PageHeader
        title={source.title}
        meta={
          <>
            <span suppressHydrationWarning>
              {when(source.occurredAt, language)}
            </span>
            {saved && ` · ${t(stateKey[saved.state])}`}
            {saved?.urgent && saved.state !== "sorted" && (
              <span className="text-bernstein">
                {" · "}
                {t("webAgents.choreUrgent")}
              </span>
            )}
          </>
        }
        actions={treeButton}
      />
      <div className="flex flex-col gap-6">
        <Link
          to="/wiki"
          search={{ ansicht: "saved" }}
          className="self-start rounded-md text-meta text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid"
        >
          ← {t("saved.title")}
        </Link>
        {saved?.note && (
          <p className="glass-tile rounded-[18px] px-4 py-3 text-body whitespace-pre-wrap text-text wrap-anywhere">
            {saved.note}
          </p>
        )}
        {(pages.length > 0 || saved?.state === "sorted") && (
          <section aria-labelledby="saved-pages">
            <h2
              id="saved-pages"
              className="pb-1 text-meta font-medium text-text-2"
            >
              {t(pages.length ? "saved.pages" : "saved.noPages")}
            </h2>
            <ul className="flex flex-col">
              {pages.map(({ slug, title, draft }) => (
                <li key={slug}>
                  <Link
                    to="/wiki/$slug"
                    params={{ slug }}
                    className="-mx-2 flex min-h-9 items-center gap-2.5 rounded-[6px] px-2 text-[15px] text-text outline-none hover-fine:bg-fill-1 focus-visible:outline-solid pointer-coarse:min-h-11"
                  >
                    <IconWiki
                      size={14}
                      aria-hidden="true"
                      className="shrink-0 text-text-3"
                    />
                    <span className="truncate">{title}</span>
                    {draft && (
                      <span className="shrink-0 text-meta text-text-3">
                        {t("publish.draft")}
                      </span>
                    )}
                  </Link>
                </li>
              ))}
            </ul>
          </section>
        )}
        <WholeText id={id} version={source.meta?.secretsRemoved} />
      </div>
    </PageColumn>
  );
}

function WholeText({ id, version }: { id: string; version: unknown }) {
  const language = useLanguage();
  const { data, error } = useQuery(textQuery(id, version ?? 0));
  const parts = useMemo(() => textParts(data ?? ""), [data]);
  if (error) return <EmptyState>{errorText(error, language)}</EmptyState>;
  return (
    <div
      data-saved-text
      className="flex flex-col gap-4 border-t border-line pt-6 text-body text-text"
    >
      {parts.map((part, i) => (
        // The parts of one text never change places.
        // biome-ignore lint/suspicious/noArrayIndexKey: see above
        <StoredText key={i}>{part}</StoredText>
      ))}
    </div>
  );
}
