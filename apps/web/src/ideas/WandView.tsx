import { Link } from "@tanstack/react-router";
import { useEffect, useMemo, useRef, useState } from "react";
import { useActors, useMe } from "../shell/data";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { EmptyState } from "../ui/EmptyState";
import { Fold } from "../ui/Fold";
import { Input } from "../ui/Input";
import { IconArrowUp, IconClock, IconSpark } from "../ui/icons";
import {
  findSimilarIdeas,
  type IdeaListItem,
  type IdeaStage,
  ideaId,
  stageLabel,
} from "./model";
import { useIdeaMutations, useRoundStatus } from "./queries";

function useCountdown(endsAt: string | null | undefined, active: boolean) {
  const [state, setState] = useState<{ label: string; expired: boolean }>({
    label: "",
    expired: false,
  });
  useEffect(() => {
    if (!endsAt || !active) {
      setState({ label: "", expired: false });
      return;
    }
    const update = () => {
      const diff = new Date(endsAt).getTime() - Date.now();
      if (diff <= 0) {
        setState({ label: "Zeit abgelaufen", expired: true });
        return;
      }
      const mins = Math.floor(diff / 60_000);
      const secs = Math.floor((diff % 60_000) / 1000);
      setState({
        label: `${mins}:${String(secs).padStart(2, "0")}`,
        expired: false,
      });
    };
    update();
    const timer = setInterval(update, 1000);
    return () => clearInterval(timer);
  }, [endsAt, active]);
  return state;
}

export function WandView({
  ideas,
  allIdeas,
  captureRef,
  roundRequested = false,
  onRoundRequestHandled,
}: {
  ideas: IdeaListItem[];
  allIdeas: IdeaListItem[];
  captureRef: React.RefObject<HTMLInputElement | null>;
  /** Set by the page's menu ("Abstimmung starten"): opens the dialog once. */
  roundRequested?: boolean;
  /** Called when the request was taken, so a later remount does not replay it. */
  onRoundRequestHandled?: () => void;
}) {
  const [title, setTitle] = useState("");
  const [summary, setSummary] = useState("");
  const [showSummary, setShowSummary] = useState(false);
  const [busy, setBusy] = useState(false);
  const [stageFilter, setStageFilter] = useState<"aktiv" | IdeaStage>("aktiv");
  const [sort, setSort] = useState<"newest" | "votes" | "wert">("newest");
  const [roundDialogOpen, setRoundDialogOpen] = useState(false);
  const [roundMinutes, setRoundMinutes] = useState(5);
  const [roundVotesEach, setRoundVotesEach] = useState(3);
  const [dismissedRoundId, setDismissedRoundId] = useState<string | null>(null);

  const me = useMe();
  const actors = useActors();
  const { run } = useIdeaMutations();
  const { data: round } = useRoundStatus();
  const roundActive = Boolean(round && !round.closedAt);
  const countdown = useCountdown(round?.endsAt, roundActive);
  const roundExpired = roundActive && countdown.expired;
  useEffect(() => {
    if (!roundRequested) return;
    setRoundDialogOpen(true);
    onRoundRequestHandled?.();
  }, [roundRequested, onRoundRequestHandled]);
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
    if (!clean || busy) return;
    setBusy(true);
    try {
      const created = await run(
        "idea.create",
        {
          title: clean,
          summary: summary.trim() || undefined,
        },
        `${ideaId(0).replace("0", "")}Idee auf der Wand`,
        true,
      );
      if (!created) return;
      setTitle("");
      setSummary("");
      setShowSummary(false);
      // Keep focus in the capture bar so ideas can be typed one after another
      if (created) inputRef.current?.focus();
    } finally {
      setBusy(false);
    }
  }

  async function toggleVote(item: IdeaListItem) {
    if (roundActive && round) {
      if (roundExpired) return;
      const voted = round.myVotes.includes(item.num);
      await run("idea.round.vote", {
        idea: item.num,
        roundId: round.id,
        remove: voted || undefined,
      });
      return;
    }
    await run(item.myVote ? "idea.unvote" : "idea.vote", { id: item.num });
  }

  async function startRound(e: React.FormEvent) {
    e.preventDefault();
    await run(
      "idea.round.start",
      { minutes: roundMinutes, votesEach: roundVotesEach },
      `Verdeckte Abstimmung gestartet (${roundMinutes} Min.)`,
    );
    setRoundDialogOpen(false);
  }

  async function closeRound() {
    if (!round) return;
    await run("idea.round.close", { id: round.id }, "Abstimmung aufgedeckt");
  }

  const remainingRoundVotes =
    roundActive && round ? round.votesEach - round.myVotes.length : 0;

  return (
    <div className="flex flex-col gap-5">
      {/* Fast capture bar: stays focused, Enter adds immediately */}
      <form
        onSubmit={capture}
        className="glass-tile flex flex-col gap-2.5 rounded-[20px] p-3.5 sm:p-4"
      >
        <div className="flex flex-col gap-2 sm:flex-row sm:items-center">
          <Input
            ref={inputRef}
            maxLength={140}
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder="Neue Idee festhalten …"
            className="h-11 flex-1 text-[15.5px]"
          />
          <div className="flex items-center gap-2">
            <Button
              variant="ghost"
              size="md"
              onClick={() => setShowSummary((v) => !v)}
              className="max-sm:flex-1"
            >
              {showSummary ? "Ohne Kurztext" : "+ Problem"}
            </Button>
            <Button
              type="submit"
              variant="primary"
              size="md"
              disabled={!title.trim() || busy}
              className="max-sm:flex-1"
            >
              An die Wand
            </Button>
          </div>
        </div>

        {showSummary && (
          <Input
            maxLength={600}
            value={summary}
            onChange={(e) => setSummary(e.target.value)}
            placeholder="Wer hat welches Problem? (1–2 Sätze, optional)"
            className="h-10 text-meta"
          />
        )}

        {similar.length > 0 && (
          <div className="rounded-card bg-fill-1 px-3 py-2 shadow-[inset_0_0_0_1px_var(--color-line)]">
            <p className="mb-1 text-[12px] font-medium text-text-3">
              Ähnliche Ideen bereits vorhanden – vielleicht ergänzen statt
              doppeln:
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
                  <span className="max-w-[210px] truncate">{item.title}</span>
                  <span className="text-[11px] text-text-3">
                    · {stageLabel[item.stage]}
                  </span>
                </Link>
              ))}
            </div>
          </div>
        )}
      </form>

      {/* Active blind voting round banner */}
      {roundActive && round && (
        <div className="glass-tile relative overflow-hidden rounded-[18px] p-4 shadow-[inset_0_0_0_1px_rgb(111_157_255/0.4)]">
          <span
            aria-hidden="true"
            className="pointer-events-none absolute top-3 bottom-3 left-0 w-[3px] rounded-full bg-strom shadow-[0_0_14px_var(--color-strom)]"
          />
          <div className="flex flex-wrap items-center justify-between gap-3 pl-2">
            <div className="flex flex-col gap-0.5">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-body font-semibold text-text">
                  Verdeckte Abstimmung läuft
                </span>
                <Chip className="h-6 font-mono text-[12px]">
                  <IconClock size={12} />
                  {countdown.label || "Zeit abgelaufen"}
                </Chip>
              </div>
              <p className="text-meta text-text-2">
                {roundExpired ? (
                  "Abstimmungszeit abgelaufen · Aufdecken, um die Ergebnisse anzuzeigen."
                ) : (
                  <>
                    Du hast noch{" "}
                    <strong className="font-semibold text-text">
                      {remainingRoundVotes} von {round.votesEach}
                    </strong>{" "}
                    Stimmen frei · Ergebnisse erst beim Aufdecken sichtbar.
                  </>
                )}
              </p>
            </div>
            <Button
              variant="primary"
              size="sm"
              onClick={() => void closeRound()}
            >
              Aufdecken
            </Button>
          </div>
        </div>
      )}

      {/* Revealed results banner from most recent closed round */}
      {round?.closedAt &&
        round.results &&
        round.results.length > 0 &&
        dismissedRoundId !== round.id && (
          <div className="glass-tile rounded-[18px] p-4">
            <div className="mb-2.5 flex items-center justify-between gap-2">
              <p className="text-meta font-semibold text-text">
                Ergebnis der letzten Abstimmung ({round.participants}{" "}
                {round.participants === 1 ? "Stimmgeber" : "Stimmgeber"})
              </p>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setDismissedRoundId(round.id)}
              >
                Ausblenden
              </Button>
            </div>
            <div className="flex flex-wrap gap-2">
              {round.results.slice(0, 6).map((res, idx) => (
                <Link
                  key={res.ideaId}
                  to="/ideen/$ref"
                  params={{ ref: ideaId(res.num) }}
                  className={cx(
                    "inline-flex items-center gap-2 rounded-full px-3 py-1.5 text-meta transition-colors hover-fine:bg-fill-3",
                    idx === 0
                      ? "bg-strom/20 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.45)]"
                      : "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)]",
                  )}
                >
                  <span className="tabular font-mono text-[12px] font-semibold text-text">
                    {res.votes}×
                  </span>
                  <span className="font-mono text-[11.5px] text-text-3">
                    {ideaId(res.num)}
                  </span>
                  <span className="max-w-[200px] truncate">{res.title}</span>
                </Link>
              ))}
            </div>
          </div>
        )}

      <Fold summary="Filtern und sortieren">
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <div className="flex flex-wrap items-center gap-1.5">
            {(
              [
                ["aktiv", "Aktiv"],
                ["funke", "Funke"],
                ["auswahl", "Auswahl"],
                ["validierung", "Validierung"],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                aria-pressed={stageFilter === key}
                onClick={() => setStageFilter(key)}
                className={cx(
                  "press h-8 rounded-full px-3 text-meta font-medium transition-colors",
                  stageFilter === key
                    ? "glass-lit text-text"
                    : "bg-fill-1 text-text-2 hover-fine:bg-fill-2 hover-fine:text-text",
                )}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="flex items-center gap-2">
            <select
              aria-label="Sortierung"
              value={sort}
              onChange={(e) =>
                setSort(e.target.value as "newest" | "votes" | "wert")
              }
              className="select-capsule"
            >
              <option value="newest">Neueste</option>
              <option value="votes">Meiste Stimmen</option>
              <option value="wert">Höchster Wert</option>
            </select>
          </div>
        </div>
      </Fold>
      {/* Idea cards grid */}
      {visible.length === 0 ? (
        <EmptyState>
          {ideas.length === 0
            ? "Hier landen eure Produktideen. Tippe oben einfach einen Titel ein und drücke Enter."
            : "Keine Ideen in dieser Phase."}
        </EmptyState>
      ) : (
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
          {visible.map((item) => {
            const owner = item.owner ? actors.byHandle.get(item.owner) : null;
            const votedInRound = Boolean(
              roundActive && round?.myVotes.includes(item.num),
            );
            const isVoted = roundActive ? votedInRound : item.myVote;

            return (
              <article
                key={item.id}
                className={cx(
                  "glass-tile group relative flex flex-col gap-3 rounded-[18px] p-4 transition-[filter,box-shadow] duration-150 hover-fine:brightness-110",
                  item.overdueExperiments > 0 &&
                    "shadow-[inset_0_0_0_1px_rgb(255_111_74/0.35)]",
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
                    <Chip
                      tone={
                        item.stage === "validierung"
                          ? "ok"
                          : item.stage === "auswahl"
                            ? "default"
                            : "draft"
                      }
                      className="h-5 px-2 text-[11.5px]"
                    >
                      {stageLabel[item.stage]}
                    </Chip>
                    {item.creatorKind === "agent" && (
                      <span
                        title={`Von Agent ${item.creator}`}
                        className="inline-flex items-center gap-1 font-mono text-[11px] text-text-3"
                      >
                        <IconSpark size={11} className="text-strom" />
                        {item.creator}
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    disabled={roundExpired}
                    onClick={() => void toggleVote(item)}
                    aria-pressed={isVoted}
                    aria-label={
                      roundExpired
                        ? "Abstimmungszeit abgelaufen"
                        : roundActive
                          ? votedInRound
                            ? "Verdeckte Stimme zurücknehmen"
                            : "Verdeckt abstimmen"
                          : item.myVote
                            ? "Stimme zurücknehmen"
                            : "Idee unterstützen"
                    }
                    className={cx(
                      "press inline-flex h-7 shrink-0 items-center gap-1 rounded-full px-2.5 text-[12.5px] font-semibold transition-colors outline-none focus-visible:outline-solid disabled:pointer-events-none disabled:opacity-45",
                      isVoted
                        ? "bg-strom/25 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.55)]"
                        : "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:bg-fill-2 hover-fine:text-text",
                    )}
                  >
                    <IconArrowUp size={12} />
                    <span className="tabular">
                      {roundActive ? (votedInRound ? "✓" : "+1") : item.votes}
                    </span>
                  </button>
                </div>

                <Link
                  to="/ideen/$ref"
                  params={{ ref: ideaId(item.num) }}
                  className="flex min-w-0 flex-1 flex-col gap-1.5 outline-none focus-visible:outline-solid"
                >
                  <h3 className="line-clamp-2 text-title font-semibold break-words text-text group-hover:text-white">
                    {item.title}
                  </h3>
                  {item.summary && (
                    <p className="line-clamp-2 text-meta text-text-2">
                      {item.summary}
                    </p>
                  )}
                </Link>

                {/* Riskiest assumption hint if present */}
                {item.riskiestAssumption && (
                  <p className="line-clamp-1 rounded-[10px] bg-fill-1 px-2.5 py-1.5 text-[12px] text-text-2">
                    <span className="text-text-3">Riskant: </span>
                    {item.riskiestAssumption.statement}
                  </p>
                )}

                <div className="mt-auto flex flex-wrap items-center gap-2 pt-1 text-[12px] text-text-3">
                  {item.evidence.einsatz > 0 ? (
                    <span className="font-medium text-minze">
                      {item.evidence.einsatz} Einsatz
                    </span>
                  ) : item.evidence.meinung > 0 ? (
                    <span>{item.evidence.meinung} Meinung</span>
                  ) : null}
                  {item.runningExperiments > 0 && (
                    <span
                      className={
                        item.overdueExperiments > 0
                          ? "font-medium text-[#ffb7a3]"
                          : "text-strom"
                      }
                    >
                      {item.runningExperiments}{" "}
                      {item.runningExperiments === 1
                        ? "Experiment"
                        : "Experimente"}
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

      {/* Start blind voting round dialog */}
      <Dialog
        open={roundDialogOpen}
        onOpenChange={setRoundDialogOpen}
        title="Verdeckte Abstimmung starten"
        description="Alle stimmen gleichzeitig ab. Niemand sieht die Stimmen der anderen, bis die Runde aufgedeckt wird."
        className="sm:w-[min(440px,calc(100vw-32px))]"
      >
        <form
          onSubmit={startRound}
          className="flex flex-col gap-4 px-6 pt-4 pb-6"
        >
          <div className="grid grid-cols-2 gap-3">
            <div className="flex flex-col gap-1.5">
              <label
                htmlFor="round-minutes"
                className="text-eyebrow font-medium text-text-3"
              >
                Dauer (Minuten)
              </label>
              <Input
                id="round-minutes"
                type="number"
                min={1}
                max={120}
                value={roundMinutes}
                onChange={(e) => setRoundMinutes(Number(e.target.value) || 5)}
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <label
                htmlFor="round-votes"
                className="text-eyebrow font-medium text-text-3"
              >
                Stimmen pro Person
              </label>
              <Input
                id="round-votes"
                type="number"
                min={1}
                max={10}
                value={roundVotesEach}
                onChange={(e) => setRoundVotesEach(Number(e.target.value) || 3)}
              />
            </div>
          </div>
          <div className="flex justify-end gap-2">
            <Button variant="ghost" onClick={() => setRoundDialogOpen(false)}>
              Abbrechen
            </Button>
            <Button variant="primary" type="submit">
              Runde starten
            </Button>
          </div>
        </form>
      </Dialog>
    </div>
  );
}
