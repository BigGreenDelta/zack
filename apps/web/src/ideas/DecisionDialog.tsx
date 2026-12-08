import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { useProjects } from "../shell/data";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input, Textarea } from "../ui/Input";
import {
  type DecisionReason,
  decisionReasonLabel,
  decisionReasons,
  type IdeaDecision,
  ideaId,
} from "./model";
import { useIdeaMutations } from "./queries";

export function DecisionDialog({
  open,
  onOpenChange,
  idea,
  initialDecision = "geparkt",
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  idea: {
    num: number;
    title: string;
    project?: { slug: string; name: string } | string | null;
  };
  initialDecision?: IdeaDecision;
}) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={`${ideaId(idea.num)} entscheiden`}
      description={idea.title}
      className="sm:w-[min(560px,calc(100vw-32px))]"
    >
      {open && (
        <DecisionForm
          idea={idea}
          initialDecision={initialDecision}
          close={() => onOpenChange(false)}
        />
      )}
    </Dialog>
  );
}

function DecisionForm({
  idea,
  initialDecision,
  close,
}: {
  idea: {
    num: number;
    title: string;
    project?: { slug: string; name: string } | string | null;
  };
  initialDecision: IdeaDecision;
  close: () => void;
}) {
  const [decision, setDecision] = useState<IdeaDecision>(initialDecision);
  const [reason, setReason] = useState<DecisionReason>(
    initialDecision === "bauen" ? "anderes" : "kein_akutes_problem",
  );
  const [failedAssumption, setFailedAssumption] = useState("");
  const [learning, setLearning] = useState("");
  const [revisitTrigger, setRevisitTrigger] = useState("");
  const [revisitOn, setRevisitOn] = useState("");
  const [createProject, setCreateProject] = useState(true);
  const [existingProject, setExistingProject] = useState("");
  const [projectName, setProjectName] = useState(idea.title);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const projects = useProjects();
  const { run } = useIdeaMutations();
  const navigate = useNavigate();

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    if (decision === "geparkt" || decision === "verworfen") {
      if (!learning.trim()) {
        setError(
          "Halte kurz fest, was wir gelernt haben oder wiederverwenden können.",
        );
        return;
      }
      if (decision === "geparkt" && !revisitTrigger.trim()) {
        setError("Nenne einen konkreten Auslöser („Wieder ansehen, wenn …“).");
        return;
      }
    }
    setBusy(true);
    try {
      if (decision === "bauen") {
        if (createProject) {
          const promoted = await run(
            "idea.promote",
            {
              id: idea.num,
              to: "project",
              reason,
              learning: learning.trim() || undefined,
              ...(existingProject
                ? { project: existingProject }
                : { name: projectName.trim() || idea.title, tier: "produkt" }),
            },
            `${ideaId(idea.num)} als Projekt gestartet`,
          );
          close();
          if (promoted.to === "project") {
            void navigate({
              to: "/projekte/$slug",
              params: { slug: promoted.project.slug },
            });
          }
          return;
        }
        await run(
          "idea.decide",
          {
            id: idea.num,
            decision: "bauen",
            reason,
            learning: learning.trim() || undefined,
          },
          `${ideaId(idea.num)} auf Bauen gesetzt`,
          true,
        );
        close();
        return;
      }
      await run(
        "idea.decide",
        {
          id: idea.num,
          decision,
          reason,
          failedAssumption: failedAssumption.trim() || undefined,
          learning: learning.trim(),
          revisitTrigger:
            decision === "geparkt" ? revisitTrigger.trim() : undefined,
          revisitOn:
            decision === "geparkt" && revisitOn ? revisitOn : undefined,
        },
        decision === "geparkt"
          ? `${ideaId(idea.num)} geparkt`
          : `${ideaId(idea.num)} verworfen`,
        true,
      );
      close();
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      onSubmit={submit}
      className="flex max-h-[78dvh] flex-col gap-4 overflow-y-auto px-6 pt-4 pb-6"
    >
      <div className="segmented w-fit">
        {(
          [
            ["bauen", "Bauen"],
            ["geparkt", "Parken"],
            ["verworfen", "Verwerfen"],
          ] as const
        ).map(([value, label]) => (
          <button
            key={value}
            type="button"
            aria-pressed={decision === value}
            onClick={() => {
              setDecision(value);
              if (value === "bauen") setReason("anderes");
              setError(null);
            }}
            className="segment"
          >
            {label}
          </button>
        ))}
      </div>

      {decision === "bauen" ? (
        <div className="flex flex-col gap-3">
          <label className="flex cursor-pointer items-center gap-2.5 text-body text-text">
            <input
              type="checkbox"
              checked={createProject}
              onChange={(e) => setCreateProject(e.target.checked)}
              className="size-4 accent-strom"
            />
            Direkt ein Projekt anlegen (oder verknüpfen) und offene Aufgaben
            übernehmen
          </label>
          {createProject && (
            <div className="glass-tile flex flex-col gap-3 rounded-card p-3.5">
              <label className="flex flex-col gap-1.5">
                <span className="text-eyebrow font-medium text-text-3">
                  Bestehendes Projekt verknüpfen (optional)
                </span>
                <select
                  value={existingProject}
                  onChange={(e) => setExistingProject(e.target.value)}
                  className="well select-field h-10 w-full rounded-control px-3 text-meta text-text outline-none"
                >
                  <option value="">Neues Produkt-Projekt anlegen</option>
                  {projects.list.map((p) => (
                    <option key={p.id} value={p.slug}>
                      {p.name}
                    </option>
                  ))}
                </select>
              </label>
              {!existingProject && (
                <div className="flex flex-col gap-1.5">
                  <label
                    htmlFor="decision-project-name"
                    className="text-eyebrow font-medium text-text-3"
                  >
                    Projektname
                  </label>
                  <Input
                    id="decision-project-name"
                    value={projectName}
                    onChange={(e) => setProjectName(e.target.value)}
                    placeholder="Name des Projekts"
                  />
                </div>
              )}
            </div>
          )}
          <label className="flex flex-col gap-1.5">
            <span className="text-eyebrow font-medium text-text-3">Grund</span>
            <select
              value={reason}
              onChange={(e) => setReason(e.target.value as DecisionReason)}
              className="well select-field h-10 w-full rounded-control px-3 text-meta text-text outline-none"
            >
              {decisionReasons.map((r) => (
                <option key={r} value={r}>
                  {decisionReasonLabel[r]}
                </option>
              ))}
            </select>
          </label>
          <div className="flex flex-col gap-1.5">
            <label
              htmlFor="decision-build-note"
              className="text-eyebrow font-medium text-text-3"
            >
              Notiz zur Entscheidung (optional)
            </label>
            <Textarea
              id="decision-build-note"
              value={learning}
              onChange={(e) => setLearning(e.target.value)}
              placeholder="Welche Belege haben den Ausschlag gegeben?"
              className="min-h-[60px]"
            />
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-3.5">
          <p className="text-meta text-text-2">
            Das Entscheidungsprotokoll bewahrt euer Wissen, damit tote Ideen
            nicht in sechs Monaten neu diskutiert werden.
          </p>
          <label className="flex flex-col gap-1.5">
            <span className="text-eyebrow font-medium text-text-3">Grund</span>
            <select
              value={reason}
              onChange={(e) => setReason(e.target.value as DecisionReason)}
              className="well select-field h-11 w-full rounded-card px-3.5 text-body text-text outline-none"
            >
              {decisionReasons.map((r) => (
                <option key={r} value={r}>
                  {decisionReasonLabel[r]}
                </option>
              ))}
            </select>
          </label>
          <div className="flex flex-col gap-1.5">
            <label
              htmlFor="decision-failed"
              className="text-eyebrow font-medium text-text-3"
            >
              Welche Annahme ist gescheitert + Zahlen (optional)
            </label>
            <Textarea
              id="decision-failed"
              value={failedAssumption}
              onChange={(e) => setFailedAssumption(e.target.value)}
              placeholder="z. B. 0 von 12 Kanzleien wollten 200 €/Monat zahlen; CTR lag bei 0,8 %."
              className="min-h-[60px]"
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <label
              htmlFor="decision-learning"
              className="text-eyebrow font-medium text-text-3"
            >
              Was haben wir gelernt / was lässt sich wiederverwenden? *
            </label>
            <Textarea
              id="decision-learning"
              value={learning}
              onChange={(e) => setLearning(e.target.value)}
              placeholder="Kurz und ehrlich in 1–2 Sätzen."
              className="min-h-[64px]"
              aria-invalid={error ? "true" : undefined}
            />
          </div>
          {decision === "geparkt" && (
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-[1fr_160px]">
              <div className="flex flex-col gap-1.5">
                <label
                  htmlFor="decision-revisit-trigger"
                  className="text-eyebrow font-medium text-text-3"
                >
                  Wieder ansehen, wenn … *
                </label>
                <Input
                  id="decision-revisit-trigger"
                  value={revisitTrigger}
                  onChange={(e) => setRevisitTrigger(e.target.value)}
                  placeholder="z. B. DATEV-API öffentlich ist"
                />
              </div>
              <div className="flex flex-col gap-1.5">
                <label
                  htmlFor="decision-revisit-on"
                  className="text-eyebrow font-medium text-text-3"
                >
                  Wiedervorlage (optional)
                </label>
                <Input
                  id="decision-revisit-on"
                  type="date"
                  value={revisitOn}
                  onChange={(e) => setRevisitOn(e.target.value)}
                />
              </div>
            </div>
          )}
        </div>
      )}

      <FieldMessage>{error}</FieldMessage>

      <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
        <Button variant="ghost" onClick={close}>
          Abbrechen
        </Button>
        <Button
          type="submit"
          variant={
            decision === "bauen"
              ? "primary"
              : decision === "verworfen"
                ? "danger"
                : "secondary"
          }
          disabled={busy}
        >
          {decision === "bauen"
            ? createProject
              ? "Bauen & Projekt starten"
              : "Auf Bauen setzen"
            : decision === "geparkt"
              ? "Idee parken"
              : "Idee verwerfen"}
        </Button>
      </div>
    </form>
  );
}
