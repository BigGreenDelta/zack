import { useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { errorText, op, opKey } from "../lib/api";
import { shellQueries } from "../shell/data";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { IconCheck, IconWiki } from "../ui/icons";
import { toast } from "../ui/Toast";
import type { InboxItem } from "./model";

type DigestLine = NonNullable<InboxItem["digestLines"]>[number];

const lineBadge: Record<
  DigestLine["kind"],
  { label: string; tone: "default" | "draft" | "gold" | "warn" }
> = {
  doc_suggestion: { label: "Vorschlag", tone: "gold" },
  doc_draft: { label: "Entwurf", tone: "draft" },
  stale_doc: { label: "Stimmt das noch?", tone: "warn" },
  dormant_project: { label: "Ruhend", tone: "default" },
  lint: { label: "Hinweis", tone: "default" },
  more: { label: "Später", tone: "default" },
};

const resolutionLabel: Record<string, string> = {
  applied: "Übernommen",
  dismissed: "Verworfen",
  approved: "Freigegeben",
  rejected: "Verworfen",
  verified: "Bestätigt",
  woken: "Aufgeweckt",
};

function formatBerlinDay(day: string | null) {
  if (!day) return "Heute";
  const parts = day.split("-");
  if (parts.length !== 3) return day;
  return `${parts[2]}.${parts[1]}.${parts[0]}`;
}

export function InboxDigest({ items }: { items: InboxItem[] }) {
  const client = useQueryClient();
  const [busyId, setBusyId] = useState<string | null>(null);
  const [doneIds, setDoneIds] = useState<Record<string, string>>({});

  const digests = items.filter(
    (item) => item.kind === "memory_digest" && item.memoryDigestId,
  );
  if (!digests.length) return null;

  const refresh = () => {
    void client.invalidateQueries({ queryKey: shellQueries.inbox.queryKey });
    void client.invalidateQueries({ queryKey: opKey("doc.list") });
    void client.invalidateQueries({ queryKey: opKey("project.list") });
  };

  const runLine = async (
    lineId: string,
    fn: () => Promise<unknown>,
    label: string,
  ) => {
    setBusyId(lineId);
    try {
      await fn();
      setDoneIds((prev) => ({ ...prev, [lineId]: label }));
      toast(label);
      refresh();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusyId(null);
    }
  };

  const clearDigest = async (inboxId: string) => {
    setBusyId(inboxId);
    try {
      await op("inbox.clear", { id: inboxId, action: "done" });
      toast("Tagesübersicht erledigt.");
      refresh();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusyId(null);
    }
  };

  return (
    <section aria-label="Gedächtnis-Tagesübersicht" className="my-4 space-y-3">
      {digests.map((item) => {
        const lines = item.digestLines ?? [];
        return (
          <article
            key={item.id}
            data-memory-digest=""
            className="glass-tile rounded-panel border border-line p-4 sm:p-5"
          >
            <div className="flex flex-wrap items-start gap-3">
              <span className="mt-0.5 text-strom">
                <IconWiki size={18} />
              </span>
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  <h2 className="text-title font-semibold text-text">
                    Gedächtnis · {formatBerlinDay(item.digestDay)}
                  </h2>
                  <Chip>
                    {lines.filter((line) => line.kind !== "more").length} Punkte
                  </Chip>
                </div>
                {item.digestSummary && lines.length === 0 && (
                  <p className="mt-1 text-meta text-text-2">
                    {item.digestSummary}
                  </p>
                )}
              </div>
              <Button
                size="sm"
                variant="ghost"
                disabled={busyId === item.id}
                onClick={() => void clearDigest(item.id)}
              >
                Erledigt
              </Button>
            </div>

            {lines.length > 0 && (
              <ul className="mt-3 divide-y divide-line border-t border-line">
                {lines.map((line) => {
                  if (line.kind === "more")
                    return (
                      <li key={line.id} className="py-3 text-meta text-text-2">
                        {line.label}
                      </li>
                    );
                  const resolved = line.resolved || Boolean(doneIds[line.id]);
                  const badge = lineBadge[line.kind];
                  const isBusy = busyId === line.id;
                  return (
                    <li
                      key={line.id}
                      className="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:gap-3"
                    >
                      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
                        <Chip tone={badge.tone} className="text-[12px]">
                          {badge.label}
                        </Chip>
                        <div className="min-w-0 flex-1 text-[14px] leading-snug text-text">
                          {line.kind === "dormant_project" ? (
                            <Link
                              to="/projekte/$slug"
                              params={{ slug: line.ref }}
                              className="hover-fine:underline"
                            >
                              {line.label}
                            </Link>
                          ) : (
                            <Link
                              to="/wiki/$slug"
                              params={{ slug: line.ref }}
                              className="hover-fine:underline"
                            >
                              {line.label}
                            </Link>
                          )}
                        </div>
                      </div>

                      {resolved ? (
                        <span className="inline-flex items-center gap-1 text-meta text-minze">
                          <IconCheck size={14} />
                          {doneIds[line.id] ??
                            resolutionLabel[line.resolution ?? ""] ??
                            "Erledigt"}
                        </span>
                      ) : (
                        <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                          {line.kind === "dormant_project" && (
                            <Button
                              size="sm"
                              disabled={isBusy}
                              onClick={() =>
                                void runLine(
                                  line.id,
                                  () =>
                                    op("project.wake", { slug: line.actionId }),
                                  "Aufgeweckt",
                                )
                              }
                            >
                              Aufwecken
                            </Button>
                          )}
                          {line.kind === "stale_doc" && (
                            <Button
                              size="sm"
                              disabled={isBusy}
                              onClick={() =>
                                void runLine(
                                  line.id,
                                  () =>
                                    op("doc.verify", { slug: line.actionId }),
                                  "Bestätigt",
                                )
                              }
                            >
                              Stimmt noch
                            </Button>
                          )}
                          {line.kind === "doc_suggestion" && (
                            <>
                              <Button
                                size="sm"
                                variant="primary"
                                disabled={isBusy}
                                onClick={() =>
                                  void runLine(
                                    line.id,
                                    () =>
                                      op("suggestion.apply", {
                                        id: line.actionId,
                                      }),
                                    "Übernommen",
                                  )
                                }
                              >
                                Übernehmen
                              </Button>
                              <Button
                                size="sm"
                                variant="ghost"
                                disabled={isBusy}
                                onClick={() =>
                                  void runLine(
                                    line.id,
                                    () =>
                                      op("suggestion.dismiss", {
                                        id: line.actionId,
                                      }),
                                    "Verworfen",
                                  )
                                }
                              >
                                Verwerfen
                              </Button>
                            </>
                          )}
                          {line.kind === "doc_draft" && (
                            <>
                              <Button
                                size="sm"
                                variant="primary"
                                disabled={isBusy}
                                onClick={() =>
                                  void runLine(
                                    line.id,
                                    () =>
                                      op("doc.approve", {
                                        slug: line.actionId,
                                      }),
                                    "Freigegeben",
                                  )
                                }
                              >
                                Freigeben
                              </Button>
                              <Button
                                size="sm"
                                variant="ghost"
                                disabled={isBusy}
                                onClick={() =>
                                  void runLine(
                                    line.id,
                                    () =>
                                      op("doc.reject", { slug: line.actionId }),
                                    "Verworfen",
                                  )
                                }
                              >
                                Verwerfen
                              </Button>
                            </>
                          )}
                          {line.kind === "lint" && (
                            <Link
                              to="/wiki/$slug"
                              params={{ slug: line.ref }}
                              className="inline-flex h-8 items-center rounded-full px-2.5 text-meta font-medium text-strom hover-fine:bg-fill-2"
                            >
                              Prüfen
                            </Link>
                          )}
                        </div>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </article>
        );
      })}
    </section>
  );
}
