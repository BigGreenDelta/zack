import { useInfiniteQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useLanguage, useT } from "../../i18n";
import { errorText } from "../../lib/api";
import { timeAgo } from "../../tasks/model";
import { Button } from "../../ui/Button";
import { cx } from "../../ui/cx";
import { EmptyState } from "../../ui/EmptyState";
import { IconTranscript } from "../../ui/icons";
import { parseTime } from "../model";
import { type SavedRow, savedQuery, stateKey } from "./queries";

/** "Saved" in the page tree and on the start page, with how many still wait. */
export function SavedLink({
  onNavigate,
  className,
}: {
  onNavigate?: () => void;
  className?: string;
}) {
  const t = useT();
  const { data } = useInfiniteQuery(savedQuery);
  const rows = data?.pages.flat() ?? [];
  if (!rows.length) return null;
  const open = rows.filter((row) => row.saved?.state !== "sorted").length;
  return (
    <Link
      to="/wiki"
      search={{ ansicht: "saved" }}
      onClick={onNavigate}
      className={cx(
        "flex min-h-[30px] items-center rounded-[6px] px-2 text-[14px] text-text-2 outline-none transition-colors duration-100 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-11 pointer-coarse:text-body",
        className,
      )}
    >
      <IconTranscript
        size={14}
        aria-hidden="true"
        className="mr-2 shrink-0 text-text-3"
      />
      <span className="flex-1">{t("saved.title")}</span>
      {open > 0 && (
        <span className="text-meta tabular text-text-3">{open}</span>
      )}
    </Link>
  );
}

/** The section: every stored chat, the ones that still wait on top. */
export function SavedList() {
  const t = useT();
  const language = useLanguage();
  const list = useInfiniteQuery(savedQuery);
  const rows = list.data?.pages.flat() ?? [];
  if (list.isPending) return <div className="min-h-48" />;
  if (list.isError && !list.data)
    return <EmptyState>{errorText(list.error, language)}</EmptyState>;
  if (!rows.length) return <EmptyState>{t("saved.empty")}</EmptyState>;
  const open = rows.filter((row) => row.saved?.state !== "sorted");
  const sorted = rows.filter((row) => row.saved?.state === "sorted");
  return (
    <div className="flex flex-col gap-8">
      {open.length > 0 && (
        <ul className="flex flex-col">
          {open.map((row) => (
            <Row key={row.id} row={row} />
          ))}
        </ul>
      )}
      {sorted.length > 0 && (
        <section aria-labelledby="saved-sorted">
          <h2
            id="saved-sorted"
            className="pb-1 text-meta font-medium text-text-2"
          >
            {t("saved.sorted")}
          </h2>
          <ul className="flex flex-col">
            {sorted.map((row) => (
              <Row key={row.id} row={row} />
            ))}
          </ul>
        </section>
      )}
      {list.hasNextPage && (
        <Button
          variant="ghost"
          className="self-center"
          disabled={list.isFetchingNextPage}
          onClick={() => void list.fetchNextPage()}
        >
          {t("webHistory.loadOlder")}
        </Button>
      )}
    </div>
  );
}

function Row({ row: { id, title, occurredAt, saved } }: { row: SavedRow }) {
  const t = useT();
  const language = useLanguage();
  if (!saved) return null;
  return (
    <li>
      <Link
        to="/wiki/saved/$id"
        params={{ id }}
        className="-mx-2 flex min-h-11 flex-col justify-center gap-0.5 rounded-[6px] px-2 py-1.5 outline-none transition-colors duration-100 hover-fine:bg-fill-1 focus-visible:outline-solid"
      >
        <span className="flex min-w-0 items-baseline gap-3">
          <span className="min-w-0 flex-1 truncate text-[15px] text-text">
            {title}
          </span>
          <span
            suppressHydrationWarning
            className="shrink-0 text-meta text-text-3"
          >
            {timeAgo(
              new Date(parseTime(occurredAt)).toISOString(),
              undefined,
              language,
            )}
          </span>
        </span>
        {(saved.state !== "sorted" || saved.note) && (
          <span className="truncate text-meta text-text-3">
            {saved.state !== "sorted" && (
              <span className="text-text-2">{t(stateKey[saved.state])}</span>
            )}
            {saved.urgent && saved.state !== "sorted" && (
              <span className="text-bernstein">
                {" · "}
                {t("webAgents.choreUrgent")}
              </span>
            )}
            {saved.state !== "sorted" && saved.note && " · "}
            {saved.note}
          </span>
        )}
      </Link>
    </li>
  );
}
