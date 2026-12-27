import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { useFormat, useLanguage, useT } from "../i18n";
import { errorText, opQuery } from "../lib/api";
import { useAreaOn } from "../shell/areas";
import { useOpenTask } from "../shell/shell-state";
import { useTaskKeyLookup } from "../tasks/key-index";
import { decisionLabel } from "../tasks/labels";
import { cx } from "../ui/cx";
import { IconChevron } from "../ui/icons";

type Section = "roadmap" | "knowledge";

/**
 * The quiet line under the status: what else there is to know about the
 * project. Roadmap and knowledge open in place; `children` (time, origin)
 * stand in the same line.
 */
export function ProjectBrief({
  slug,
  children,
}: {
  slug: string;
  children?: ReactNode;
}) {
  const t = useT();
  const format = useFormat();
  const language = useLanguage();
  const wiki = useAreaOn("wiki");
  const keyFor = useTaskKeyLookup();
  const openTask = useOpenTask();
  const [selected, setSelected] = useState<Section>();
  const section = !wiki && selected === "knowledge" ? undefined : selected;
  const query = useQuery({
    ...opQuery("project.get", { slug, brief: true }),
    enabled: !!section,
  });
  const { brief, roadmap = [], moreRoadmap } = query.data ?? {};
  const button = (key: Section) => (
    <button
      type="button"
      data-own-enter
      className={cx(
        "press flex min-h-9 items-center gap-1.5 rounded-lg text-meta font-medium outline-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-10",
        section === key ? "text-text" : "text-text-2",
      )}
      aria-expanded={section === key}
      onClick={() => setSelected(section === key ? undefined : key)}
    >
      {t(key === "roadmap" ? "common.roadmap" : "common.knowledge")}
      <span className={section === key ? "rotate-90" : undefined}>
        <IconChevron size={12} />
      </span>
    </button>
  );
  return (
    <section data-own-enter>
      <div className="mt-1.5 flex flex-wrap items-center gap-x-5">
        {button("roadmap")}
        {wiki && button("knowledge")}
        {children}
      </div>
      {section && (
        <div
          className="mb-3 divide-y divide-line border-y border-line text-meta text-text-2"
          aria-busy={query.isPending}
        >
          {query.isError ? (
            <div role="alert" className="py-3">
              {errorText(query.error, language)}{" "}
              <button
                type="button"
                className="underline"
                disabled={query.isFetching}
                onClick={() => void query.refetch()}
              >
                {t("webTasks.retry")}
              </button>
            </div>
          ) : query.isPending ? (
            <p className="py-3">{t("webTasks.loading")}</p>
          ) : section === "roadmap" ? (
            <>
              {!roadmap.length && (
                <p className="py-3">{t("common.roadmapNone")}</p>
              )}
              {roadmap.map((row) => {
                const num = row.task;
                const detail = (
                  <>
                    <span className="tabular text-text-3">
                      {num === null
                        ? t("common.milestone")
                        : row.date
                          ? t("common.deadline")
                          : keyFor(num)}
                      {row.date && (
                        <>
                          {" "}
                          ·{" "}
                          {format.dayMonthYear(
                            new Date(`${row.date}T12:00:00`),
                          )}
                        </>
                      )}
                    </span>
                    <span className="flex flex-wrap items-baseline gap-x-2">
                      <strong className="font-medium text-text">
                        {row.title}
                      </strong>
                      {row.assignee && <span>@{row.assignee}</span>}
                    </span>
                    {row.decision && (
                      <span className="text-bernstein">
                        {decisionLabel(t, row.decision)}
                      </span>
                    )}
                    {row.blocker && (
                      <span className="text-bernstein">{row.blocker}</span>
                    )}
                    {row.dependency && (
                      <span className="text-bernstein">
                        {t("taskPrefix.depends", {
                          key: keyFor(row.dependency),
                        })}
                      </span>
                    )}
                    {row.next && (
                      <span>
                        {t("common.nextStep")} · {row.next}
                      </span>
                    )}
                  </>
                );
                const style =
                  "flex min-w-0 w-full flex-col gap-0.5 px-1 py-2.5 text-left [overflow-wrap:anywhere]";
                return num === null ? (
                  <div key={row.milestone} className={style}>
                    {detail}
                  </div>
                ) : (
                  <button
                    type="button"
                    key={num}
                    className={cx(style, "hover-fine:bg-fill-1")}
                    onClick={() => openTask(num)}
                  >
                    {detail}
                  </button>
                );
              })}
              {moreRoadmap && <p className="py-2">{t("common.roadmapMore")}</p>}
            </>
          ) : (
            <>
              <p className="py-2 text-text-3">
                {brief?.pages?.length
                  ? t("common.briefScope")
                  : t("common.noBrief")}
              </p>
              {brief?.pages?.map((page) => (
                <div key={page.slug} className="py-3 [overflow-wrap:anywhere]">
                  <Link
                    className="font-medium text-text hover:underline"
                    to="/wiki/$slug"
                    params={{ slug: page.slug }}
                  >
                    {page.title}
                  </Link>
                  {page.standUpdatedAt && (
                    <span className="ml-2 text-text-3">
                      {format.dayMonthYear(page.standUpdatedAt)}
                    </span>
                  )}
                  {page.stale && (
                    <span className="ml-2 text-bernstein">
                      {t("common.decisionStale")}
                    </span>
                  )}
                  {page.stand && (
                    <p className="mt-1 whitespace-pre-wrap">{page.stand}</p>
                  )}
                  {page.agentNotes && (
                    <details className="mt-1">
                      <summary className="cursor-pointer">
                        {t("webWiki.agentenNotizen")}
                      </summary>
                      <p className="mt-1 whitespace-pre-wrap font-mono">
                        {page.agentNotes}
                      </p>
                    </details>
                  )}
                </div>
              ))}
              {brief?.recentVerlauf?.map((entry) => (
                <div key={entry.id} className="py-2 [overflow-wrap:anywhere]">
                  <p>{entry.text}</p>
                  <Link
                    className="text-text-3 hover:underline"
                    to="/wiki/$slug"
                    params={{ slug: entry.doc }}
                  >
                    {entry.at} · {entry.source || entry.doc}
                  </Link>
                </div>
              ))}
              {brief?.budget.truncated && (
                <Link className="block py-2 underline" to="/wiki">
                  {t("common.briefMore")}
                </Link>
              )}
            </>
          )}
        </div>
      )}
    </section>
  );
}
