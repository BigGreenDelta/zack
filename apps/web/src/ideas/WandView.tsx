import { Link } from "@tanstack/react-router";
import { useMemo, useRef, useState } from "react";
import { TextMark, useNewNotes } from "../drafts/NoteText";
import { useT } from "../i18n";
import { inputLimit } from "../lib/limits";
import { useActors, useMe } from "../shell/data";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { EmptyState } from "../ui/EmptyState";
import { Fold } from "../ui/Fold";
import { Input } from "../ui/Input";
import { IconAgent, IconArrowUp } from "../ui/icons";
import { barChip, barChipIdle, barChipOn } from "../ui/Toolbar";
import {
  findSimilarIdeas,
  type IdeaListItem,
  type IdeaStage,
  ideaId,
  stageLabel,
} from "./model";
import { useIdeaMutations } from "./queries";

export function WandView({
  ideas,
  allIdeas,
  captureRef,
}: {
  ideas: IdeaListItem[];
  allIdeas: IdeaListItem[];
  captureRef: React.RefObject<HTMLInputElement | null>;
}) {
  const t = useT();
  const [title, setTitle] = useState("");
  const notes = useNewNotes();
  const [summary, setSummary] = useState("");
  const [showSummary, setShowSummary] = useState(false);
  const [busy, setBusy] = useState(false);
  const [stageFilter, setStageFilter] = useState<"aktiv" | IdeaStage>("aktiv");
  const [sort, setSort] = useState<"newest" | "votes" | "wert">("newest");

  const me = useMe();
  const actors = useActors();
  const { run } = useIdeaMutations();
  const localRef = useRef<HTMLInputElement>(null);
  const inputRef = captureRef ?? localRef;

  const similar = useMemo(
    () => findSimilarIdeas(title, allIdeas),
    [title, allIdeas],
  );

  const visible = useMemo(() => {
    const base =
      stageFilter === "aktiv"
        ? ideas.filter(
            (i) =>
              i.stage === "funke" ||
              i.stage === "auswahl" ||
              i.stage === "validierung",
          )
        : ideas.filter((i) => i.stage === stageFilter);
    return [...base].sort((a, b) => {
      if (sort === "votes") return b.votes - a.votes || b.num - a.num;
      if (sort === "wert")
        return (b.avgWert ?? 0) - (a.avgWert ?? 0) || b.votes - a.votes;
      return b.createdAt.localeCompare(a.createdAt);
    });
  }, [ideas, stageFilter, sort]);

  async function capture(e: React.FormEvent) {
    e.preventDefault();
    const clean = title.trim();
    if (!clean || busy || notes.uploading) return;
    setBusy(true);
    try {
      const created = await run(
        "idea.create",
        {
          title: clean,
          summary: summary.trim() || undefined,
          notesMd: notes.value,
        },
        t("webIdeas.ideaOnBoard"),
        true,
      );
      if (!created) return;
      setTitle("");
      setSummary("");
      notes.clear();
      setShowSummary(false);
      // Keep focus in the capture bar so ideas can be typed one after another
      if (created) inputRef.current?.focus();
    } finally {
      setBusy(false);
    }
  }

  async function toggleVote(item: IdeaListItem) {
    await run(item.myVote ? "idea.unvote" : "idea.vote", { id: item.num });
  }

  return (
    <div className="flex flex-col gap-5">
      {/* Fast capture bar: stays focused, Enter adds immediately */}
      <form onSubmit={capture} className="flex flex-col gap-2.5">
        <div className="flex flex-col gap-2 sm:flex-row sm:items-center">
          <Input
            ref={inputRef}
            maxLength={inputLimit("ideaTitle", me.kind)}
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder={t("webIdeas.neueIdeeFesthalten")}
            className="h-11 text-[15.5px] sm:flex-1"
          />
          <div className="flex items-center gap-2">
            <Button
              variant="ghost"
              size="md"
              onClick={() => setShowSummary((v) => !v)}
              className="max-sm:flex-1"
            >
              {showSummary ? t("webIdeas.ohneKurztext") : t("webIdeas.problem")}
            </Button>
            <Button
              type="submit"
              variant="primary"
              size="md"
              disabled={!title.trim() || busy || notes.uploading}
              className="max-sm:flex-1"
            >
              {t("webIdeas.anDieWand")}
            </Button>
          </div>
        </div>

        {showSummary && (
          <Input
            maxLength={inputLimit("ideaShort", me.kind)}
            value={summary}
            onChange={(e) => setSummary(e.target.value)}
            placeholder={t("webIdeas.werHatWelchesProblem2")}
            className="h-10 text-meta"
          />
        )}

        {notes.field}
        {similar.length > 0 && (
          <div className="rounded-card bg-fill-1 px-3 py-2 shadow-[inset_0_0_0_1px_var(--color-line)]">
            <p className="mb-1 text-[12px] font-medium text-text-3">
              {t("webIdeas.aehnlicheIdeenBereitsVorhanden2")}
            </p>
            <div className="flex flex-wrap gap-1.5">
              {similar.map((item) => (
                <Link
                  key={item.id}
                  to="/ideen/$ref"
                  params={{ ref: ideaId(item.num) }}
                  className="inline-flex max-w-full items-center gap-1.5 rounded-full bg-fill-2 px-2.5 py-1 text-[12.5px] text-text transition-colors hover-fine:bg-fill-3"
                >
                  <span className="font-mono text-[11.5px] text-text-3">
                    {ideaId(item.num)}
                  </span>
                  <span className="max-w-[210px] truncate">
                    {item.title}
                    <TextMark show={item.sharedDraft} />
                  </span>
                  <span className="text-[11px] text-text-3">
                    · {t(stageLabel[item.stage])}
                  </span>
                </Link>
              ))}
            </div>
          </div>
        )}
      </form>

      <Fold summary={t("webIdeas.filterSort")}>
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <div className="flex flex-wrap items-center gap-1.5">
            {(
              [
                ["aktiv", t("webIdeas.activeOnly")],
                ["funke", t("webIdeas.spark")],
                ["auswahl", t("webIdeas.shortlist")],
                ["validierung", t("webIdeas.validation")],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                aria-pressed={stageFilter === key}
                onClick={() => setStageFilter(key)}
                className={cx(
                  barChip,
                  stageFilter === key ? barChipOn : barChipIdle,
                )}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="flex items-center gap-2">
            <select
              aria-label={t("webIdeas.sortierung")}
              value={sort}
              onChange={(e) =>
                setSort(e.target.value as "newest" | "votes" | "wert")
              }
              className="select-capsule"
            >
              <option value="newest">{t("webIdeas.neueste")}</option>
              <option value="votes">{t("webIdeas.meisteStimmen")}</option>
              <option value="wert">{t("webIdeas.hoechsterWert")}</option>
            </select>
          </div>
        </div>
      </Fold>
      {/* Idea cards grid */}
      {visible.length === 0 ? (
        <EmptyState>
          {ideas.length === 0
            ? t("webIdeas.hierLandenEureProduktideen")
            : t("webIdeas.keineIdeenInDieser")}
        </EmptyState>
      ) : (
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
          {visible.map((item) => {
            const owner = item.owner ? actors.byHandle.get(item.owner) : null;
            return (
              <article
                key={item.id}
                className={cx(
                  "glass-tile group relative flex flex-col gap-3 rounded-panel p-4 transition-colors duration-150 hover-fine:bg-fill-2",
                )}
              >
                {item.overdueExperiments > 0 && (
                  <span
                    aria-hidden="true"
                    className="edge-glut absolute top-4 bottom-4 left-0 w-[3px] rounded-full"
                  />
                )}
                <div className="flex items-center justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-2">
                    <span className="font-mono text-[12px] text-text-3">
                      {ideaId(item.num)}
                    </span>
                    <span className="text-[12.5px] font-medium text-text-2">
                      {t(stageLabel[item.stage])}
                    </span>
                    {item.creatorKind === "agent" && (
                      <span
                        title={t("webIdeas.vonAgent", {
                          creator: item.creator,
                        })}
                        className="inline-flex items-center gap-1 font-mono text-[11px] text-text-3"
                      >
                        <IconAgent size={11} className="text-strom" />
                        {item.creator}
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    onClick={() => void toggleVote(item)}
                    aria-pressed={item.myVote}
                    aria-label={
                      item.myVote
                        ? t("webIdeas.stimmeZuruecknehmen")
                        : t("webIdeas.ideeUnterstuetzen")
                    }
                    className={cx(
                      "press touch-hit inline-flex h-7 shrink-0 items-center gap-1 rounded-full px-2.5 text-[12.5px] font-semibold transition-colors outline-none focus-visible:outline-solid disabled:pointer-events-none disabled:opacity-45",
                      item.myVote
                        ? "bg-fill-3 text-text"
                        : "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:bg-fill-2 hover-fine:text-text",
                    )}
                  >
                    <IconArrowUp size={12} />
                    <span className="tabular">{item.votes}</span>
                  </button>
                </div>

                <Link
                  to="/ideen/$ref"
                  params={{ ref: ideaId(item.num) }}
                  className="flex min-w-0 flex-1 flex-col gap-1.5 outline-none focus-visible:outline-solid"
                >
                  <h3 className="line-clamp-2 text-title font-semibold break-words text-text group-hover:text-contrast">
                    {item.title}
                    <TextMark show={item.sharedDraft} />
                  </h3>
                  {item.summary && (
                    <p className="line-clamp-2 text-meta text-text-2">
                      {item.summary}
                    </p>
                  )}
                </Link>

                {/* Riskiest assumption hint if present */}
                {item.riskiestAssumption && (
                  <p className="line-clamp-1 text-[12.5px] text-text-2">
                    <span className="text-text-3">
                      {t("webIdeas.riskant")}{" "}
                    </span>
                    {item.riskiestAssumption.statement}
                  </p>
                )}

                <div className="mt-auto flex flex-wrap items-center gap-2 pt-1 text-[12px] text-text-3">
                  {item.evidence.einsatz > 0 ? (
                    <span className="font-medium text-text-2">
                      {t("webIdeas.einsatz", {
                        einsatz: item.evidence.einsatz,
                      })}
                    </span>
                  ) : item.evidence.meinung > 0 ? (
                    <span>
                      {t("webIdeas.meinung3", {
                        meinung: item.evidence.meinung,
                      })}
                    </span>
                  ) : null}
                  {item.runningExperiments > 0 && (
                    <span
                      className={
                        item.overdueExperiments > 0
                          ? "font-medium text-glut-ink"
                          : "text-text-2"
                      }
                    >
                      {item.runningExperiments}{" "}
                      {item.runningExperiments === 1
                        ? t("webIdeas.experiment")
                        : t("webIdeas.experimente")}
                    </span>
                  )}
                  <span className="ml-auto flex items-center gap-1.5">
                    {owner && (
                      <Avatar
                        actor={owner}
                        size="xs"
                        me={owner.handle === me.handle}
                      />
                    )}
                  </span>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}
