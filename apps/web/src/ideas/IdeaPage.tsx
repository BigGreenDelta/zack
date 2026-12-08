import { Link } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { useActors, useMe } from "../shell/data";
import { PageColumn } from "../shell/PageHeader";
import { useOpenTask } from "../shell/shell-state";
import { statusLabel, taskId } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { Input, Textarea } from "../ui/Input";
import {
  IconArrowUp,
  IconLink,
  IconPlus,
  IconSpark,
  IconTrash,
} from "../ui/icons";
import { ringState, StateRing } from "../ui/StateRing";
import { ConcludeExperimentDialog } from "./ConcludeExperimentDialog";
import { DecisionDialog } from "./DecisionDialog";
import {
  type AssumptionKind,
  type AssumptionLevel,
  type AssumptionState,
  assumptionKindLabel,
  assumptionStateLabel,
  decisionReasonLabel,
  type EvidenceKind,
  type EvidenceStrength,
  type EvidenceVerdict,
  evidenceKindLabel,
  evidenceStrengthLabel,
  evidenceVerdictLabel,
  formatShortDate,
  type IdeaDecision,
  type IdeaDetail,
  ideaId,
  outcomeLabel,
  stageLabel,
} from "./model";
import { useIdeaMutations } from "./queries";
import { type MatrixPoint, ScatterMatrix } from "./ScatterMatrix";
import { StartExperimentDialog } from "./StartExperimentDialog";

const briefFields = [
  {
    key: "briefForWhom",
    label: "Für wen?",
    placeholder: "Konkrete Zielgruppe / Rolle",
  },
  {
    key: "briefProblem",
    label: "Welches Problem?",
    placeholder: "Wiederkehrender Schmerz im Alltag",
  },
  {
    key: "briefToday",
    label: "Wie lösen sie es heute?",
    placeholder: "Workaround, Excel, Agentur, Wettbewerber",
  },
  {
    key: "briefSolution",
    label: "Unsere Lösung in einem Satz",
    placeholder: "Was genau liefern wir?",
  },
  {
    key: "briefWhyNow",
    label: "Warum wir, warum jetzt?",
    placeholder: "Unser Vorteil oder aktueller Auslöser",
  },
] as const;

export function IdeaPage({ idea }: { idea: IdeaDetail }) {
  const me = useMe();
  const actors = useActors();
  const openTask = useOpenTask();
  const { run } = useIdeaMutations();

  // Editable header + brief + notes
  const [title, setTitle] = useState(idea.title);
  const [summary, setSummary] = useState(idea.summary ?? "");
  const [brief, setBrief] = useState({
    briefForWhom: idea.briefForWhom ?? "",
    briefProblem: idea.briefProblem ?? "",
    briefToday: idea.briefToday ?? "",
    briefSolution: idea.briefSolution ?? "",
    briefWhyNow: idea.briefWhyNow ?? "",
  });
  const [notesMd, setNotesMd] = useState(idea.notesMd ?? "");
  const [briefOpen, setBriefOpen] = useState(
    Boolean(
      idea.briefForWhom ||
        idea.briefProblem ||
        idea.briefToday ||
        idea.briefSolution ||
        idea.briefWhyNow,
    ),
  );

  // Sync local state when switching ideas or after server updates
  useEffect(() => {
    setTitle(idea.title);
    setSummary(idea.summary ?? "");
    setBrief({
      briefForWhom: idea.briefForWhom ?? "",
      briefProblem: idea.briefProblem ?? "",
      briefToday: idea.briefToday ?? "",
      briefSolution: idea.briefSolution ?? "",
      briefWhyNow: idea.briefWhyNow ?? "",
    });
    setNotesMd(idea.notesMd ?? "");
  }, [
    idea.title,
    idea.summary,
    idea.briefForWhom,
    idea.briefProblem,
    idea.briefToday,
    idea.briefSolution,
    idea.briefWhyNow,
    idea.notesMd,
  ]);

  // Dialogs
  const [decisionOpen, setDecisionOpen] = useState<IdeaDecision | null>(null);
  const [startExpOpen, setStartExpOpen] = useState<{
    open: boolean;
    playbook?: string | null;
  }>({ open: false });
  const [concludingExp, setConcludingExp] = useState<
    IdeaDetail["experiments"][number] | null
  >(null);

  // Assumptions UI
  const [assumptionMode, setAssumptionMode] = useState<"list" | "matrix">(
    "list",
  );
  const [newStatement, setNewStatement] = useState("");
  const [newKind, setNewKind] = useState<AssumptionKind>("wollen");
  const [newImp, setNewImp] = useState<AssumptionLevel>("hoch");
  const [newUnc, setNewUnc] = useState<AssumptionLevel>("hoch");

  // Evidence UI
  const [showEvidenceForm, setShowEvidenceForm] = useState(false);
  const [evKind, setEvKind] = useState<EvidenceKind>("gespraech");
  const [evText, setEvText] = useState("");
  const [evValue, setEvValue] = useState("");
  const [evSource, setEvSource] = useState("");
  const [evLink, setEvLink] = useState("");
  const [evVerdict, setEvVerdict] = useState<EvidenceVerdict>("stuetzt");
  const [evStrength, setEvStrength] = useState<EvidenceStrength>("einsatz");
  const [evAssumption, setEvAssumption] = useState("");
  const [evExperiment, setEvExperiment] = useState("");

  // Comment UI
  const [commentText, setCommentText] = useState("");

  const isDecided =
    idea.stage === "bauen" ||
    idea.stage === "geparkt" ||
    idea.stage === "verworfen";
  const riskiest = idea.assumptions.find((a) => a.isRiskiest) ?? null;

  const saveTitleSummary = () => {
    const cleanTitle = title.trim();
    if (!cleanTitle) {
      setTitle(idea.title);
      return;
    }
    const cleanSummary = summary.trim() || null;
    if (cleanTitle === idea.title && cleanSummary === (idea.summary ?? null))
      return;
    void run(
      "idea.update",
      { id: idea.num, title: cleanTitle, summary: cleanSummary },
      "Gespeichert",
      true,
    );
  };

  const saveBrief = () => {
    void run(
      "idea.update",
      {
        id: idea.num,
        briefForWhom: brief.briefForWhom.trim() || null,
        briefProblem: brief.briefProblem.trim() || null,
        briefToday: brief.briefToday.trim() || null,
        briefSolution: brief.briefSolution.trim() || null,
        briefWhyNow: brief.briefWhyNow.trim() || null,
      },
      "Steckbrief gespeichert",
      true,
    );
  };

  const saveNotes = () => {
    const clean = notesMd.trim() || null;
    if (clean === (idea.notesMd ?? null)) return;
    void run(
      "idea.update",
      { id: idea.num, notesMd: clean },
      "Notizen gespeichert",
      true,
    );
  };

  const setRating = (
    field: "wert" | "aufwand" | "sicherheit",
    value: number,
  ) => {
    const base = idea.ratings.myRating ?? {
      wert: Math.round(idea.ratings.averages.wert ?? 3),
      aufwand: Math.round(idea.ratings.averages.aufwand ?? 3),
      sicherheit: Math.round(idea.ratings.averages.sicherheit ?? 2),
    };
    void run("idea.rate", { id: idea.num, ...base, [field]: value });
  };

  const addAssumption = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newStatement.trim()) return;
    await run(
      "assumption.add",
      {
        idea: idea.num,
        statement: newStatement.trim(),
        kind: newKind,
        importance: newImp,
        uncertainty: newUnc,
      },
      "Annahme hinzugefügt",
      true,
    );
    setNewStatement("");
  };

  const addEvidence = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!evText.trim()) return;
    await run(
      "evidence.add",
      {
        idea: idea.num,
        kind: evKind,
        text: evText.trim(),
        value: evValue.trim() || null,
        sourceLabel: evSource.trim() || null,
        link: evLink.trim() || null,
        verdict: evVerdict,
        strength: evStrength,
        assumption: evAssumption || null,
        experiment: evExperiment || null,
      },
      `Beleg (${evidenceStrengthLabel[evStrength]}) festgehalten`,
      true,
    );
    setEvText("");
    setEvValue("");
    setEvSource("");
    setEvLink("");
    setShowEvidenceForm(false);
  };

  const addComment = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!commentText.trim()) return;
    await run("idea.comment.add", {
      id: idea.num,
      text: commentText.trim(),
    });
    setCommentText("");
  };

  const assumptionPoints: MatrixPoint[] = idea.assumptions
    .filter((a) => a.state === "offen" || a.state === "wird_geprueft")
    .map((a) => ({
      id: a.id,
      label: a.statement,
      sublabel: `${assumptionKindLabel[a.kind]} · ${assumptionStateLabel[a.state]}`,
      x: a.uncertainty === "hoch" ? 2 : 1,
      y: a.importance === "hoch" ? 2 : 1,
      tone: a.isRiskiest
        ? "glut"
        : a.state === "wird_geprueft"
          ? "strom"
          : a.importance === "hoch" && a.uncertainty === "hoch"
            ? "bernstein"
            : "neutral",
      strong: a.isRiskiest,
    }));

  const highConfidenceWithoutProof =
    (idea.ratings.averages.sicherheit ?? 0) >= 4 &&
    idea.evidenceSummary.einsatz === 0;

  return (
    <PageColumn wide>
      {/* The title where every page has it (see shell/PageHeader). */}
      <div className="pt-[30px] max-md:pt-5">
        <Textarea
          bare
          data-own-size
          value={title}
          maxLength={140}
          onChange={(e) => setTitle(e.target.value)}
          onBlur={saveTitleSummary}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              e.currentTarget.blur();
            }
          }}
          aria-label="Ideentitel"
          className="-mb-[3px] w-full pb-[3px] text-page font-semibold text-text [field-sizing:content] max-md:text-[42px] max-md:leading-[46px]"
        />
      </div>
      {/* The meta line: where it sits, its stage, owner and votes */}
      <div className="mt-1 flex flex-wrap items-center gap-2 pb-5 max-md:pb-4">
        <Link
          to="/ideen"
          className="text-meta font-medium text-text-2 transition-colors hover-fine:text-text"
        >
          ← Ideen
        </Link>
        <span className="text-text-3">/</span>
        <span className="font-mono text-meta text-text-2">
          {ideaId(idea.num)}
        </span>
        <Chip
          tone={
            idea.stage === "bauen" || idea.stage === "validierung"
              ? "ok"
              : idea.stage === "geparkt"
                ? "warn"
                : idea.stage === "verworfen"
                  ? "danger"
                  : "default"
          }
        >
          {stageLabel[idea.stage]}
        </Chip>
        {idea.creatorKind === "agent" && (
          <Chip className="font-mono text-[12px]">
            <IconSpark size={12} className="text-strom" />
            {idea.creator}
          </Chip>
        )}
        {idea.project && (
          <Link
            to="/projekte/$slug"
            params={{ slug: idea.project.slug }}
            className="inline-flex items-center gap-1.5 rounded-full bg-minze/12 px-2.5 py-1 text-[12.5px] font-medium text-minze shadow-[inset_0_0_0_1px_rgb(98_230_180/0.3)] hover-fine:bg-minze/20"
          >
            <IconLink size={12} />
            Projekt: {idea.project.name}
          </Link>
        )}
        <div className="ml-auto flex flex-wrap items-center gap-2">
          <select
            aria-label="Verantwortlich"
            value={idea.owner ?? ""}
            onChange={(e) =>
              void run(
                "idea.update",
                { id: idea.num, owner: e.target.value || null },
                "Verantwortliche Person geändert",
              )
            }
            className="select-capsule h-8 text-[12.5px]"
          >
            <option value="">Ohne Owner</option>
            {actors.humans.map((h) => (
              <option key={h.id} value={h.handle}>
                {h.name}
              </option>
            ))}
          </select>
          <button
            type="button"
            onClick={() =>
              void run(idea.votes.myVote ? "idea.unvote" : "idea.vote", {
                id: idea.num,
              })
            }
            aria-pressed={idea.votes.myVote}
            className={cx(
              "press inline-flex h-8 items-center gap-1.5 rounded-full px-3 text-meta font-semibold transition-colors",
              idea.votes.myVote
                ? "bg-strom/25 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.55)]"
                : "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:bg-fill-2 hover-fine:text-text",
            )}
          >
            <IconArrowUp size={13} />
            <span className="tabular">{idea.votes.count}</span>
          </button>
        </div>
      </div>

      {/* Title and 1-2 sentence summary */}
      <div className="mb-5 flex flex-col gap-2">
        <Textarea
          bare
          data-own-size
          value={summary}
          maxLength={600}
          onChange={(e) => setSummary(e.target.value)}
          onBlur={saveTitleSummary}
          placeholder="Kurzbeschreibung: Wer hat welches Problem? (1–2 Sätze)"
          aria-label="Kurzbeschreibung"
          className="text-lede text-text-2"
        />
      </div>

      {/* Decision bar OR Decision record */}
      {isDecided ? (
        <section className="glass-tile relative mb-6 rounded-[20px] p-4 sm:p-5">
          <span
            aria-hidden="true"
            className={cx(
              "absolute top-4 bottom-4 left-0 w-[3px] rounded-full",
              idea.stage === "bauen"
                ? "bg-minze shadow-[0_0_14px_var(--color-minze)]"
                : idea.stage === "geparkt"
                  ? "edge-bernstein"
                  : "edge-glut",
            )}
          />
          <div className="flex flex-wrap items-start justify-between gap-3 pl-2">
            <div className="flex flex-col gap-1.5">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-title font-semibold text-text">
                  Entschieden: {stageLabel[idea.stage]}
                </span>
                {idea.decisionReason && (
                  <Chip>{decisionReasonLabel[idea.decisionReason]}</Chip>
                )}
                {idea.decidedAt && (
                  <span className="text-meta text-text-3">
                    am {formatShortDate(idea.decidedAt)}
                    {idea.decidedByHandle ? ` · @${idea.decidedByHandle}` : ""}
                  </span>
                )}
              </div>
              {idea.decisionFailedAssumption && (
                <p className="text-meta text-text-2">
                  <strong className="font-medium text-text">
                    Gescheiterte Annahme / Zahlen:{" "}
                  </strong>
                  {idea.decisionFailedAssumption}
                </p>
              )}
              {idea.decisionLearning && (
                <p className="text-body text-text">
                  <strong className="font-medium text-text-2">
                    Erkenntnis:{" "}
                  </strong>
                  {idea.decisionLearning}
                </p>
              )}
              {idea.revisitTrigger && (
                <p className="text-meta text-bernstein">
                  Wieder ansehen, wenn: {idea.revisitTrigger}
                  {idea.revisitOn
                    ? ` (Wiedervorlage ${formatShortDate(idea.revisitOn)})`
                    : ""}
                </p>
              )}
            </div>
            <div className="flex items-center gap-2">
              {idea.stage === "bauen" && !idea.project && (
                <Button
                  variant="primary"
                  size="sm"
                  onClick={() => setDecisionOpen("bauen")}
                >
                  Projekt anlegen
                </Button>
              )}
              <Button
                variant="secondary"
                size="sm"
                onClick={() =>
                  void run(
                    "idea.reopen",
                    { id: idea.num },
                    `${ideaId(idea.num)} wieder geöffnet`,
                    true,
                  )
                }
              >
                Wieder öffnen
              </Button>
            </div>
          </div>
        </section>
      ) : (
        <section className="glass-tile mb-6 flex flex-wrap items-center justify-between gap-3 rounded-[18px] px-4 py-3">
          <div className="flex flex-wrap items-center gap-1.5">
            {(["funke", "auswahl", "validierung"] as const).map((st) => (
              <button
                key={st}
                type="button"
                aria-pressed={idea.stage === st}
                onClick={() =>
                  void run(
                    "idea.stage",
                    { id: idea.num, stage: st },
                    `Phase: ${stageLabel[st]}`,
                    true,
                  )
                }
                className={cx(
                  "press h-8 rounded-full px-3 text-meta font-medium transition-colors",
                  idea.stage === st
                    ? "glass-lit text-text"
                    : "bg-fill-1 text-text-2 hover-fine:bg-fill-2 hover-fine:text-text",
                )}
              >
                {stageLabel[st]}
              </button>
            ))}
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setDecisionOpen("bauen")}
            >
              Bauen
            </Button>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setDecisionOpen("geparkt")}
            >
              Parken
            </Button>
            <Button
              variant="danger"
              size="sm"
              onClick={() => setDecisionOpen("verworfen")}
            >
              Verwerfen
            </Button>
          </div>
        </section>
      )}

      {/* Riskiest assumption callout + one suggested next step */}
      {!isDecided && (
        <section className="glass-tile relative mb-6 overflow-hidden rounded-[20px] p-4 sm:p-5">
          <span
            aria-hidden="true"
            className={cx(
              "absolute top-4 bottom-4 left-0 w-[3px] rounded-full",
              riskiest ? "edge-glut" : "bg-strom",
            )}
          />
          <div className="flex flex-col gap-3 pl-2 sm:flex-row sm:items-center sm:justify-between">
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-eyebrow font-semibold tracking-wide text-text-3 uppercase">
                  {riskiest ? "Riskanteste Annahme" : "Nächster Schritt"}
                </span>
                {riskiest && (
                  <Chip tone="danger" className="h-5 px-2 text-[11px]">
                    {assumptionKindLabel[riskiest.kind]}
                  </Chip>
                )}
              </div>
              <p className="mt-1 text-title font-semibold text-text">
                {riskiest ? riskiest.statement : idea.suggestedNextStep.label}
              </p>
              <p className="mt-0.5 text-meta text-text-2">
                {riskiest
                  ? `Empfohlener Schritt: ${idea.suggestedNextStep.label} — ${idea.suggestedNextStep.reason}`
                  : idea.suggestedNextStep.reason}
              </p>
            </div>
            <div className="flex shrink-0 items-center gap-2">
              {(() => {
                const runningExp = idea.experiments.find(
                  (e) => e.state === "laeuft",
                );
                if (!idea.suggestedNextStep.playbook && runningExp) {
                  return (
                    <Button
                      variant="primary"
                      onClick={() => setConcludingExp(runningExp)}
                    >
                      Experiment auswerten
                    </Button>
                  );
                }
                return (
                  <Button
                    variant="primary"
                    onClick={() =>
                      setStartExpOpen({
                        open: true,
                        playbook: idea.suggestedNextStep.playbook,
                      })
                    }
                  >
                    {idea.suggestedNextStep.playbook
                      ? idea.suggestedNextStep.label.replace(
                          /( starten)?$/,
                          " starten",
                        )
                      : "Experiment starten"}
                  </Button>
                );
              })()}
            </div>
          </div>
        </section>
      )}

      {/* Main two-column responsive layout */}
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-[minmax(0,1fr)_340px]">
        {/* Left column: Brief, Assumptions, Experiments, Evidence, Notes & Comments */}
        <div className="flex min-w-0 flex-col gap-6">
          {/* Brief (Steckbrief) */}
          <section className="glass-tile rounded-[20px] p-4 sm:p-5">
            <div className="flex items-center justify-between gap-2">
              <h2 className="text-title font-semibold text-text">Steckbrief</h2>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setBriefOpen((v) => !v)}
              >
                {briefOpen ? "Einklappen" : "Ausfüllen"}
              </Button>
            </div>
            {briefOpen ? (
              <div className="mt-3.5 flex flex-col gap-3">
                {briefFields.map((field) => (
                  <div key={field.key} className="flex flex-col gap-1">
                    <label
                      htmlFor={`idea-${field.key}`}
                      className="text-eyebrow font-medium text-text-3"
                    >
                      {field.label}
                    </label>
                    <Textarea
                      id={`idea-${field.key}`}
                      value={brief[field.key]}
                      maxLength={600}
                      placeholder={field.placeholder}
                      onChange={(e) =>
                        setBrief((prev) => ({
                          ...prev,
                          [field.key]: e.target.value,
                        }))
                      }
                      onBlur={saveBrief}
                      className="min-h-[42px] text-meta"
                    />
                  </div>
                ))}
              </div>
            ) : (
              <p className="mt-1.5 text-meta text-text-3">
                Optional: Für wen, welches Problem, heutiger Workaround, Lösung
                und Warum jetzt.
              </p>
            )}
          </section>

          {/* Assumptions (Annahmen) + reusable ScatterMatrix */}
          <section className="glass-tile rounded-[20px] p-4 sm:p-5">
            <div className="mb-3.5 flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-title font-semibold text-text">
                Annahmen ({idea.assumptions.length})
              </h2>
              <div className="segmented h-8">
                <button
                  type="button"
                  aria-pressed={assumptionMode === "list"}
                  onClick={() => setAssumptionMode("list")}
                  className="segment px-3 text-[12.5px]"
                >
                  Liste
                </button>
                <button
                  type="button"
                  aria-pressed={assumptionMode === "matrix"}
                  onClick={() => setAssumptionMode("matrix")}
                  className="segment px-3 text-[12.5px]"
                >
                  Matrix
                </button>
              </div>
            </div>

            {assumptionMode === "matrix" ? (
              <div className="mb-4">
                {assumptionPoints.length === 0 ? (
                  <p className="py-6 text-center text-meta text-text-3">
                    Keine offenen Annahmen für die Matrix.
                  </p>
                ) : (
                  <ScatterMatrix
                    compact
                    points={assumptionPoints}
                    minX={1}
                    maxX={2}
                    minY={1}
                    maxY={2}
                    xAxis={{
                      label: "Unsicherheit",
                      low: "Niedrig",
                      high: "Hoch",
                    }}
                    yAxis={{
                      label: "Wichtigkeit",
                      low: "Niedrig",
                      high: "Hoch",
                    }}
                    quadrants={{
                      topLeft: "Wichtig · sicher",
                      topRight: "Riskanteste · zuerst testen",
                      bottomLeft: "Später",
                      bottomRight: "Beobachten",
                      highlight: "topRight",
                    }}
                    onMove={(id, x, y) => {
                      void run(
                        "assumption.update",
                        {
                          id,
                          uncertainty: x >= 2 ? "hoch" : "niedrig",
                          importance: y >= 2 ? "hoch" : "niedrig",
                        },
                        "Annahme neu eingeordnet",
                      );
                    }}
                  />
                )}
              </div>
            ) : idea.assumptions.length === 0 ? (
              <p className="mb-4 text-meta text-text-3">
                Noch keine Annahmen festgehalten. Was muss wahr sein, damit
                diese Idee funktioniert?
              </p>
            ) : (
              <ul className="mb-4 flex flex-col gap-2">
                {idea.assumptions.map((a) => (
                  <li
                    key={a.id}
                    id={`assumption-${a.id}`}
                    className={cx(
                      "relative flex flex-col gap-2 rounded-card bg-fill-1 p-3 shadow-[inset_0_0_0_1px_var(--color-line)]",
                      a.isRiskiest &&
                        "shadow-[inset_0_0_0_1px_rgb(255_111_74/0.4)]",
                    )}
                  >
                    {a.isRiskiest && (
                      <span
                        aria-hidden="true"
                        className="edge-glut absolute top-3 bottom-3 left-0 w-[3px] rounded-full"
                      />
                    )}
                    <div className="flex flex-wrap items-start justify-between gap-2 pl-1">
                      <p className="min-w-0 flex-1 text-body font-medium text-text">
                        {a.statement}
                      </p>
                      <select
                        aria-label="Status der Annahme"
                        value={a.state}
                        onChange={(e) =>
                          void run("assumption.update", {
                            id: a.id,
                            state: e.target.value as AssumptionState,
                          })
                        }
                        className="select-capsule h-7 text-[12px]"
                      >
                        {(
                          [
                            "offen",
                            "wird_geprueft",
                            "bestaetigt",
                            "widerlegt",
                          ] as const
                        ).map((st) => (
                          <option key={st} value={st}>
                            {assumptionStateLabel[st]}
                          </option>
                        ))}
                      </select>
                    </div>
                    <div className="flex flex-wrap items-center gap-2 pl-1 text-[12px] text-text-3">
                      <span>{assumptionKindLabel[a.kind]}</span>
                      <span>· Wichtigkeit {a.importance}</span>
                      <span>· Unsicherheit {a.uncertainty}</span>
                      {a.isRiskiest && (
                        <Chip tone="danger" className="h-5 px-2 text-[11px]">
                          Riskanteste
                        </Chip>
                      )}
                      <button
                        type="button"
                        aria-label="Annahme entfernen"
                        onClick={() =>
                          void run(
                            "assumption.remove",
                            { id: a.id },
                            "Annahme entfernt",
                            true,
                          )
                        }
                        className="ml-auto rounded-full p-1 text-text-3 hover-fine:bg-fill-2 hover-fine:text-text"
                      >
                        <IconTrash size={13} />
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}

            {/* Quick add assumption */}
            <form
              onSubmit={addAssumption}
              className="flex flex-col gap-2 rounded-card bg-fill-1 p-3"
            >
              <Input
                value={newStatement}
                onChange={(e) => setNewStatement(e.target.value)}
                placeholder="Neue Annahme: Was muss wahr sein?"
                className="h-10 text-meta"
              />
              <div className="flex flex-wrap items-center gap-2">
                <select
                  aria-label="Art der Annahme"
                  value={newKind}
                  onChange={(e) => setNewKind(e.target.value as AssumptionKind)}
                  className="select-capsule h-8 text-[12.5px]"
                >
                  <option value="wollen">Wollen sie es?</option>
                  <option value="zahlen">Zahlt es sich aus?</option>
                  <option value="bauen">Können wir es bauen?</option>
                </select>
                <select
                  aria-label="Wichtigkeit"
                  value={newImp}
                  onChange={(e) => setNewImp(e.target.value as AssumptionLevel)}
                  className="select-capsule h-8 text-[12.5px]"
                >
                  <option value="hoch">Wichtigkeit hoch</option>
                  <option value="niedrig">Wichtigkeit niedrig</option>
                </select>
                <select
                  aria-label="Unsicherheit"
                  value={newUnc}
                  onChange={(e) => setNewUnc(e.target.value as AssumptionLevel)}
                  className="select-capsule h-8 text-[12.5px]"
                >
                  <option value="hoch">Unsicherheit hoch</option>
                  <option value="niedrig">Unsicherheit niedrig</option>
                </select>
                <Button
                  type="submit"
                  variant="secondary"
                  size="sm"
                  disabled={!newStatement.trim()}
                  className="ml-auto"
                >
                  Hinzufügen
                </Button>
              </div>
            </form>
          </section>

          {/* Experiments */}
          <section className="glass-tile rounded-[20px] p-4 sm:p-5">
            <div className="mb-3.5 flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-title font-semibold text-text">
                Experimente ({idea.experiments.length})
              </h2>
              <Button
                variant="secondary"
                size="sm"
                icon={<IconPlus size={13} />}
                onClick={() => setStartExpOpen({ open: true })}
              >
                Aus Vorlage starten
              </Button>
            </div>

            {idea.experiments.length === 0 ? (
              <p className="text-meta text-text-3">
                Noch kein Experiment gelaufen. Starte in zwei Klicks einen Test
                aus einer Vorlage.
              </p>
            ) : (
              <div className="flex flex-col gap-3">
                {idea.experiments.map((exp) => {
                  const thresholdChanged =
                    exp.initialThreshold &&
                    exp.initialThreshold !== exp.threshold;
                  return (
                    <div
                      key={exp.id}
                      id={`experiment-${exp.id}`}
                      className={cx(
                        "relative flex flex-col gap-2.5 rounded-card bg-fill-1 p-3.5 shadow-[inset_0_0_0_1px_var(--color-line)]",
                        exp.isOverdue &&
                          "shadow-[inset_0_0_0_1px_rgb(255_111_74/0.4)]",
                      )}
                    >
                      {exp.isOverdue && (
                        <span
                          aria-hidden="true"
                          className="edge-glut absolute top-3 bottom-3 left-0 w-[3px] rounded-full"
                        />
                      )}
                      <div className="flex flex-wrap items-start justify-between gap-2 pl-1">
                        <div>
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="text-body font-semibold text-text">
                              {exp.title}
                            </span>
                            {exp.state === "laeuft" ? (
                              <Chip
                                tone={exp.isOverdue ? "danger" : "default"}
                                className="h-5 px-2 text-[11px]"
                              >
                                {exp.isOverdue ? "Überfällig" : "Läuft"}
                              </Chip>
                            ) : exp.outcome ? (
                              <Chip
                                tone={
                                  exp.outcome === "bestanden"
                                    ? "ok"
                                    : exp.outcome === "durchgefallen"
                                      ? "danger"
                                      : "warn"
                                }
                                className="h-5 px-2 text-[11px]"
                              >
                                {outcomeLabel[exp.outcome]}
                              </Chip>
                            ) : (
                              <Chip
                                tone="draft"
                                className="h-5 px-2 text-[11px]"
                              >
                                Entwurf
                              </Chip>
                            )}
                          </div>
                          <p className="mt-1 text-meta text-text-2">
                            {exp.hypothesis}
                          </p>
                        </div>
                        {exp.state === "laeuft" && (
                          <Button
                            variant="secondary"
                            size="sm"
                            onClick={() => setConcludingExp(exp)}
                          >
                            Auswerten
                          </Button>
                        )}
                      </div>

                      <div className="pl-1 text-[12.5px] text-text-3">
                        <span>Schwelle: {exp.threshold}</span>
                        {thresholdChanged && (
                          <span className="ml-2 text-bernstein">
                            (nach Start geändert · Start: {exp.initialThreshold}
                            )
                          </span>
                        )}
                        {exp.dueOn && (
                          <span className="ml-2">
                            · bis {formatShortDate(exp.dueOn)}
                          </span>
                        )}
                      </div>

                      {exp.result && (
                        <div className="rounded-[10px] bg-fill-1 px-3 py-2 text-meta">
                          <p className="font-medium text-text">
                            Ergebnis: {exp.result}
                          </p>
                          {exp.learning && (
                            <p className="mt-0.5 text-text-2">{exp.learning}</p>
                          )}
                        </div>
                      )}

                      {exp.tasks.length > 0 && (
                        <div className="flex flex-col gap-1 border-t border-line pt-2 pl-1">
                          <span className="text-[11.5px] font-medium text-text-3">
                            Aufgaben ({exp.tasksDone}/{exp.tasksTotal})
                          </span>
                          {exp.tasks.map((t) => (
                            <button
                              key={t.id}
                              type="button"
                              onClick={() => openTask(t.num)}
                              className="flex items-center gap-2 rounded-[8px] px-2 py-1 text-left text-meta text-text transition-colors hover-fine:bg-fill-2"
                            >
                              <StateRing
                                size={15}
                                state={ringState({
                                  status: t.status,
                                  blocker: null,
                                  assigneeKind: t.assigneeKind,
                                })}
                              />
                              <span
                                className={cx(
                                  "min-w-0 flex-1 truncate",
                                  t.status === "done" &&
                                    "text-text-3 line-through",
                                )}
                              >
                                {t.title}
                              </span>
                              <span className="shrink-0 font-mono text-[11.5px] text-text-3">
                                {taskId(t.num)}
                              </span>
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </section>

          {/* Evidence (Belege) */}
          <section className="glass-tile rounded-[20px] p-4 sm:p-5">
            <div className="mb-3.5 flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="text-title font-semibold text-text">
                  Belege ({idea.evidence.length})
                </h2>
                <Chip
                  tone={idea.evidenceSummary.einsatz > 0 ? "ok" : "default"}
                >
                  {idea.evidenceSummary.einsatz} Einsatz
                </Chip>
                <Chip tone="draft">{idea.evidenceSummary.meinung} Meinung</Chip>
              </div>
              <Button
                variant="secondary"
                size="sm"
                icon={<IconPlus size={13} />}
                onClick={() => setShowEvidenceForm((v) => !v)}
              >
                Beleg hinzufügen
              </Button>
            </div>

            {showEvidenceForm && (
              <form
                onSubmit={addEvidence}
                className="mb-4 flex flex-col gap-3 rounded-card bg-fill-1 p-3.5 shadow-[inset_0_0_0_1px_var(--color-line)]"
              >
                <div className="flex flex-wrap items-center gap-2">
                  <div className="segmented h-8">
                    <button
                      type="button"
                      aria-pressed={evStrength === "einsatz"}
                      onClick={() => setEvStrength("einsatz")}
                      className="segment px-3 text-[12.5px]"
                    >
                      Einsatz (stark)
                    </button>
                    <button
                      type="button"
                      aria-pressed={evStrength === "meinung"}
                      onClick={() => setEvStrength("meinung")}
                      className="segment px-3 text-[12.5px]"
                    >
                      Meinung (schwach)
                    </button>
                  </div>
                  <select
                    aria-label="Urteil"
                    value={evVerdict}
                    onChange={(e) =>
                      setEvVerdict(e.target.value as EvidenceVerdict)
                    }
                    className="select-capsule h-8 text-[12.5px]"
                  >
                    <option value="stuetzt">Stützt</option>
                    <option value="widerspricht">Widerspricht</option>
                    <option value="neutral">Neutral</option>
                  </select>
                  <select
                    aria-label="Art"
                    value={evKind}
                    onChange={(e) => setEvKind(e.target.value as EvidenceKind)}
                    className="select-capsule h-8 text-[12.5px]"
                  >
                    {(
                      [
                        "gespraech",
                        "zahl",
                        "zusage",
                        "wettbewerber",
                        "demo",
                        "sonstiges",
                      ] as const
                    ).map((k) => (
                      <option key={k} value={k}>
                        {evidenceKindLabel[k]}
                      </option>
                    ))}
                  </select>
                </div>

                <Textarea
                  value={evText}
                  onChange={(e) => setEvText(e.target.value)}
                  placeholder={
                    evStrength === "einsatz"
                      ? "Was genau wurde eingesetzt? (Geld, Terminzeit, Intro, echte Daten)"
                      : "Was wurde gesagt oder beobachtet?"
                  }
                  required
                  className="min-h-[60px] text-meta"
                />

                <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                  <Input
                    value={evSource}
                    onChange={(e) => setEvSource(e.target.value)}
                    placeholder="Von wem? (optional)"
                    className="h-9 text-meta"
                  />
                  <Input
                    value={evValue}
                    onChange={(e) => setEvValue(e.target.value)}
                    placeholder="Zahl / Betrag (optional)"
                    className="h-9 text-meta"
                  />
                  <Input
                    value={evLink}
                    onChange={(e) => setEvLink(e.target.value)}
                    placeholder="Link (optional)"
                    className="h-9 text-meta"
                  />
                </div>

                {(idea.assumptions.length > 0 ||
                  idea.experiments.length > 0) && (
                  <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                    <select
                      aria-label="Annahme zuordnen"
                      value={evAssumption}
                      onChange={(e) => setEvAssumption(e.target.value)}
                      className="well select-field h-9 rounded-control px-3 text-[12.5px] text-text outline-none"
                    >
                      <option value="">Ohne Annahme</option>
                      {idea.assumptions.map((a) => (
                        <option key={a.id} value={a.id}>
                          {a.statement.slice(0, 60)}
                        </option>
                      ))}
                    </select>
                    <select
                      aria-label="Experiment zuordnen"
                      value={evExperiment}
                      onChange={(e) => setEvExperiment(e.target.value)}
                      className="well select-field h-9 rounded-control px-3 text-[12.5px] text-text outline-none"
                    >
                      <option value="">Ohne Experiment</option>
                      {idea.experiments.map((exp) => (
                        <option key={exp.id} value={exp.id}>
                          {exp.title}
                        </option>
                      ))}
                    </select>
                  </div>
                )}

                <div className="flex justify-end gap-2">
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => setShowEvidenceForm(false)}
                  >
                    Abbrechen
                  </Button>
                  <Button type="submit" variant="primary" size="sm">
                    Beleg speichern
                  </Button>
                </div>
              </form>
            )}

            {idea.evidence.length === 0 ? (
              <p className="text-meta text-text-3">
                Noch keine Belege. Nur echter Einsatz (Geld, Termin, Intro,
                Daten) zählt stark – höfliches Lob bleibt Meinung.
              </p>
            ) : (
              <ul className="flex flex-col gap-2.5">
                {idea.evidence.map((ev) => {
                  const strong = ev.strength === "einsatz";
                  return (
                    <li
                      key={ev.id}
                      id={`evidence-${ev.id}`}
                      className={cx(
                        "relative flex flex-col gap-1.5 rounded-card p-3.5",
                        strong
                          ? "bg-fill-2 shadow-[inset_0_0_0_1px_rgb(98_230_180/0.3)]"
                          : "border border-dashed border-line-strong bg-fill-1/60",
                      )}
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <Chip
                          tone={strong ? "ok" : "draft"}
                          className="h-5 px-2 text-[11px]"
                        >
                          {evidenceStrengthLabel[ev.strength]}
                        </Chip>
                        <Chip
                          tone={
                            ev.verdict === "stuetzt"
                              ? "ok"
                              : ev.verdict === "widerspricht"
                                ? "danger"
                                : "default"
                          }
                          className="h-5 px-2 text-[11px]"
                        >
                          {evidenceVerdictLabel[ev.verdict]}
                        </Chip>
                        <span className="text-[12px] text-text-3">
                          {evidenceKindLabel[ev.kind]}
                        </span>
                        {ev.value && (
                          <span className="font-mono text-[12px] font-semibold text-text">
                            {ev.value}
                          </span>
                        )}
                        <span className="ml-auto flex items-center gap-2 text-[12px] text-text-3">
                          {ev.creatorKind === "agent" && (
                            <span className="inline-flex items-center gap-1 font-mono text-[11px]">
                              <IconSpark size={11} className="text-strom" />
                              {ev.creator}
                            </span>
                          )}
                          <span>{formatShortDate(ev.occurredOn)}</span>
                          <button
                            type="button"
                            aria-label="Beleg entfernen"
                            onClick={() =>
                              void run(
                                "evidence.remove",
                                { id: ev.id },
                                "Beleg entfernt",
                                true,
                              )
                            }
                            className="rounded-full p-1 hover-fine:bg-fill-2 hover-fine:text-text"
                          >
                            <IconTrash size={12} />
                          </button>
                        </span>
                      </div>
                      <p
                        className={cx(
                          "text-body",
                          strong ? "text-text" : "text-text-2",
                        )}
                      >
                        {ev.text}
                      </p>
                      {(ev.sourceLabel ||
                        ev.link ||
                        ev.assumptionStatement) && (
                        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px] text-text-3">
                          {ev.sourceLabel && (
                            <span>Quelle: {ev.sourceLabel}</span>
                          )}
                          {ev.assumptionStatement && (
                            <span className="truncate">
                              Annahme: {ev.assumptionStatement}
                            </span>
                          )}
                          {ev.link && (
                            <a
                              href={ev.link}
                              target="_blank"
                              rel="noreferrer"
                              className="text-strom hover-fine:underline"
                            >
                              Link öffnen ↗
                            </a>
                          )}
                        </div>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </section>

          {/* Notes + Comments & Suggestions */}
          <section className="glass-tile rounded-[20px] p-4 sm:p-5">
            <h2 className="mb-2.5 text-title font-semibold text-text">
              Notizen & Diskussion
            </h2>
            <Textarea
              value={notesMd}
              onChange={(e) => setNotesMd(e.target.value)}
              onBlur={saveNotes}
              placeholder="Markdown-Notizen, Links, offene Fragen …"
              className="mb-5 min-h-[78px] text-meta"
            />

            {idea.comments.length > 0 && (
              <ul className="mb-4 flex flex-col gap-2.5">
                {idea.comments.map((c) => {
                  const author = c.author
                    ? actors.byHandle.get(c.author)
                    : null;
                  const isSuggestion = c.kind === "suggestion" && !c.resolvedAt;
                  return (
                    <li
                      key={c.id}
                      className={cx(
                        "rounded-card p-3 text-meta",
                        c.authorKind === "agent"
                          ? "bg-fill-1 shadow-[inset_0_0_0_1px_rgb(111_157_255/0.25)]"
                          : "bg-fill-1",
                      )}
                    >
                      <div className="mb-1 flex items-center gap-2">
                        {author && (
                          <Avatar
                            actor={author}
                            size="xs"
                            me={author.handle === me.handle}
                          />
                        )}
                        <span
                          className={
                            c.authorKind === "agent"
                              ? "font-mono text-[12.5px] text-text"
                              : "font-semibold text-text"
                          }
                        >
                          {author?.kind === "human" ? author.name : c.author}
                        </span>
                        {isSuggestion && (
                          <Chip tone="draft" className="h-5 px-2 text-[11px]">
                            Vorschlag
                          </Chip>
                        )}
                        <span className="ml-auto text-[11.5px] text-text-3">
                          {formatShortDate(c.createdAt)}
                        </span>
                      </div>
                      <p className="whitespace-pre-line text-text-2">
                        {c.body}
                      </p>
                      {isSuggestion && (
                        <div className="mt-2.5 flex items-center gap-2">
                          <Button
                            size="sm"
                            variant="primary"
                            onClick={() =>
                              void run(
                                "idea.suggestion.apply",
                                { id: c.id },
                                "Vorschlag übernommen",
                                true,
                              )
                            }
                          >
                            Übernehmen
                          </Button>
                          <Button
                            size="sm"
                            variant="ghost"
                            onClick={() =>
                              void run(
                                "idea.suggestion.dismiss",
                                { id: c.id },
                                "Vorschlag verworfen",
                              )
                            }
                          >
                            Verwerfen
                          </Button>
                        </div>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}

            <form onSubmit={addComment} className="flex gap-2">
              <Input
                value={commentText}
                onChange={(e) => setCommentText(e.target.value)}
                placeholder="Kommentar schreiben …"
                className="h-10 flex-1 text-meta"
              />
              <Button
                type="submit"
                variant="secondary"
                size="sm"
                className="h-10"
                disabled={!commentText.trim()}
              >
                Senden
              </Button>
            </form>
          </section>
        </div>

        {/* Right sidebar: Ratings (Wert/Aufwand/Sicherheit + Evidence check), Linked tasks, Quick actions */}
        <aside className="flex min-w-0 flex-col gap-5">
          {/* Ratings card */}
          <section className="glass-tile flex flex-col gap-3.5 rounded-[20px] p-4 sm:p-5">
            <div className="flex items-baseline justify-between">
              <h2 className="text-title font-semibold text-text">Bewertung</h2>
              <span className="text-[12px] text-text-3">
                {idea.ratings.count}{" "}
                {idea.ratings.count === 1 ? "Stimme" : "Stimmen"}
              </span>
            </div>

            {(
              [
                ["wert", "Wert", idea.ratings.averages.wert],
                ["aufwand", "Aufwand", idea.ratings.averages.aufwand],
                ["sicherheit", "Sicherheit", idea.ratings.averages.sicherheit],
              ] as const
            ).map(([key, label, avg]) => {
              const mine = idea.ratings.myRating?.[key] ?? null;
              return (
                <div key={key} className="flex flex-col gap-1.5">
                  <div className="flex items-baseline justify-between text-meta">
                    <span className="font-medium text-text">{label}</span>
                    <span className="tabular font-mono text-[12.5px] text-text-2">
                      {avg !== null ? `Ø ${avg}` : "–"}
                    </span>
                  </div>
                  <div className="grid grid-cols-5 gap-1.5">
                    {[1, 2, 3, 4, 5].map((n) => (
                      <button
                        key={n}
                        type="button"
                        aria-pressed={mine === n}
                        onClick={() => setRating(key, n)}
                        className={cx(
                          "press h-8 rounded-[10px] font-mono text-[13px] font-semibold transition-colors",
                          mine === n
                            ? "bg-strom/25 text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.6)]"
                            : "bg-fill-1 text-text-2 hover-fine:bg-fill-2 hover-fine:text-text",
                        )}
                      >
                        {n}
                      </button>
                    ))}
                  </div>
                </div>
              );
            })}

            {/* Evidence reality check right next to Sicherheit */}
            <div
              className={cx(
                "rounded-card p-3 text-[12.5px]",
                highConfidenceWithoutProof
                  ? "bg-bernstein/12 text-bernstein shadow-[inset_0_0_0_1px_rgb(255_196_90/0.35)]"
                  : "bg-fill-1 text-text-2",
              )}
            >
              <p className="font-semibold text-text">Was die Belege sagen</p>
              <p className="mt-0.5">
                <span className="font-medium text-minze">
                  {idea.evidenceSummary.einsatz} Einsatz
                </span>
                {" · "}
                <span>{idea.evidenceSummary.meinung} Meinung</span>
                {" · "}
                <span>{idea.evidenceSummary.supports} stützen</span>
                {idea.evidenceSummary.contradicts > 0 && (
                  <span className="text-[#ffb7a3]">
                    {" · "}
                    {idea.evidenceSummary.contradicts} widersprechen
                  </span>
                )}
              </p>
              {highConfidenceWithoutProof && (
                <p className="mt-1 text-bernstein">
                  Hohe gefühlte Sicherheit, aber noch kein Einsatz-Beleg.
                </p>
              )}
            </div>
          </section>

          {/* Linked tasks + promote to task */}
          <section className="glass-tile flex flex-col gap-3 rounded-[20px] p-4 sm:p-5">
            <div className="flex items-center justify-between gap-2">
              <h2 className="text-title font-semibold text-text">
                Aufgaben ({idea.tasks.length})
              </h2>
              <Button
                variant="secondary"
                size="sm"
                onClick={() =>
                  void run(
                    "idea.promote",
                    { id: idea.num, to: "task" },
                    `Aufgabe aus ${ideaId(idea.num)} angelegt`,
                  )
                }
              >
                Aufgabe daraus machen
              </Button>
            </div>
            {idea.tasks.length === 0 ? (
              <p className="text-meta text-text-3">
                Noch keine Aufgaben verknüpft. Experimente legen ihre Schritte
                automatisch hier an.
              </p>
            ) : (
              <ul className="flex flex-col gap-1.5">
                {idea.tasks.map((t) => (
                  <li key={t.id}>
                    <button
                      type="button"
                      onClick={() => openTask(t.num)}
                      className="flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-2 text-left text-meta text-text transition-colors hover-fine:bg-fill-2"
                    >
                      <StateRing
                        size={16}
                        state={ringState({
                          status: t.status,
                          blocker: null,
                          assigneeKind: t.assigneeKind,
                        })}
                      />
                      <span className="min-w-0 flex-1 truncate">{t.title}</span>
                      <span className="shrink-0 font-mono text-[11.5px] text-text-3">
                        {taskId(t.num)} · {statusLabel[t.status]}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </section>

          {/* Source quote if extracted from transcript */}
          {idea.sourceQuote && (
            <section className="glass-tile rounded-[18px] p-4 text-meta">
              <p className="mb-1 text-eyebrow font-medium text-text-3">
                Aus einem Transkript
              </p>
              <blockquote className="border-l-2 border-line-strong pl-3 italic text-text-2">
                „{idea.sourceQuote}“
              </blockquote>
            </section>
          )}
        </aside>
      </div>

      {/* Dialogs */}
      {decisionOpen && (
        <DecisionDialog
          open={Boolean(decisionOpen)}
          onOpenChange={(open) => {
            if (!open) setDecisionOpen(null);
          }}
          idea={idea}
          initialDecision={decisionOpen}
        />
      )}
      <StartExperimentDialog
        open={startExpOpen.open}
        onOpenChange={(open) => setStartExpOpen((prev) => ({ ...prev, open }))}
        idea={idea}
        initialPlaybookSlug={startExpOpen.playbook}
      />
      {concludingExp && (
        <ConcludeExperimentDialog
          open={Boolean(concludingExp)}
          onOpenChange={(open) => {
            if (!open) setConcludingExp(null);
          }}
          experiment={concludingExp}
        />
      )}
    </PageColumn>
  );
}
