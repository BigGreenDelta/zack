import { useCallback, useEffect, useState } from "react";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { Input, Textarea } from "../ui/Input";
import {
  type IdeaDetail,
  ideaId,
  type PlaybookItem,
  playbookAssigneeLabel,
} from "./model";
import { useIdeaMutations, usePlaybooks } from "./queries";

export function StartExperimentDialog({
  open,
  onOpenChange,
  idea,
  initialPlaybookSlug,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  idea: IdeaDetail;
  initialPlaybookSlug?: string | null;
}) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title="Experiment aus Vorlage starten"
      description={`${ideaId(idea.num)} · ${idea.title}`}
      className="sm:w-[min(660px,calc(100vw-32px))]"
    >
      {open && (
        <StartExperimentBody
          idea={idea}
          initialPlaybookSlug={initialPlaybookSlug}
          close={() => onOpenChange(false)}
        />
      )}
    </Dialog>
  );
}

function addDaysIso(days: number) {
  const date = new Date();
  date.setDate(date.getDate() + days);
  return date.toISOString().slice(0, 10);
}

function StartExperimentBody({
  idea,
  initialPlaybookSlug,
  close,
}: {
  idea: IdeaDetail;
  initialPlaybookSlug?: string | null;
  close: () => void;
}) {
  const { data: playbooks = [] } = usePlaybooks();
  const [selected, setSelected] = useState<PlaybookItem | null>(null);
  const [hypothesis, setHypothesis] = useState("");
  const [metric, setMetric] = useState("");
  const [threshold, setThreshold] = useState("");
  const [dueOn, setDueOn] = useState("");
  const [assumptionIds, setAssumptionIds] = useState<string[]>(() => {
    const riskiest = idea.assumptions.find((a) => a.isRiskiest);
    return riskiest ? [riskiest.id] : [];
  });
  const [overrideWarning, setOverrideWarning] = useState(false);
  const [busy, setBusy] = useState(false);
  const { run } = useIdeaMutations();

  const pick = useCallback((pb: PlaybookItem) => {
    setSelected(pb);
    setHypothesis(pb.hypothesisTemplate);
    setMetric(pb.metric);
    setThreshold(pb.defaultThreshold);
    setDueOn(addDaysIso(pb.typicalDurationDays));
    setOverrideWarning(false);
  }, []);

  // Preselect suggested playbook if passed
  useEffect(() => {
    if (initialPlaybookSlug && !selected && playbooks.length > 0) {
      const found = playbooks.find((p) => p.slug === initialPlaybookSlug);
      if (found) pick(found);
    }
  }, [initialPlaybookSlug, playbooks, selected, pick]);

  const showProtoWarning =
    selected?.slug === "prototyp-48h" && idea.prototypeWarning;

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!selected || busy) return;
    setBusy(true);
    try {
      const res = await run(
        "experiment.start",
        {
          id: idea.num,
          playbook: selected.slug,
          hypothesis: hypothesis.trim(),
          metric: metric.trim(),
          threshold: threshold.trim(),
          dueOn: dueOn || undefined,
          assumptions: assumptionIds,
          overrideWarning: showProtoWarning ? overrideWarning : undefined,
        },
        `Experiment „${selected.name}“ gestartet (${selected.steps.length} Aufgaben angelegt)`,
      );
      if (res) close();
    } finally {
      setBusy(false);
    }
  }

  if (!selected) {
    return (
      <div className="flex max-h-[72dvh] flex-col gap-2.5 overflow-y-auto px-6 pt-4 pb-6">
        <p className="text-meta text-text-2">
          Schritt 1 von 2: Vorlage wählen. Jede Vorlage legt konkrete Aufgaben
          mit Fälligkeiten an.
        </p>
        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
          {playbooks.map((pb) => {
            const suggested = pb.slug === idea.suggestedNextStep.playbook;
            return (
              <button
                key={pb.id}
                type="button"
                onClick={() => pick(pb)}
                className={cx(
                  "glass-tile group relative flex flex-col gap-1.5 rounded-card p-3.5 text-left transition-[filter,transform] duration-150 hover-fine:brightness-125 active:scale-[0.985]",
                  suggested && "shadow-[inset_0_0_0_1px_rgb(111_157_255/0.45)]",
                )}
              >
                <div className="flex items-start justify-between gap-2">
                  <span className="text-body font-semibold text-text">
                    {pb.name}
                  </span>
                  <span className="shrink-0 font-mono text-[11.5px] text-text-3">
                    {pb.durationLabel}
                  </span>
                </div>
                <p className="line-clamp-2 text-meta text-text-2">
                  {pb.whenToUse}
                </p>
                <div className="mt-auto flex flex-wrap items-center gap-1.5 pt-1">
                  <span className="text-[12px] text-text-3">
                    {pb.steps.length} Schritte
                  </span>
                  {suggested && (
                    <Chip tone="ok" className="ml-auto h-5 px-2 text-[11px]">
                      Empfohlen
                    </Chip>
                  )}
                  {pb.notice && (
                    <Chip tone="warn" className="h-5 px-2 text-[11px]">
                      UWG-Hinweis
                    </Chip>
                  )}
                </div>
              </button>
            );
          })}
        </div>
        <div className="flex justify-end pt-2">
          <Button variant="ghost" onClick={close}>
            Schließen
          </Button>
        </div>
      </div>
    );
  }

  return (
    <form
      onSubmit={submit}
      className="flex max-h-[75dvh] flex-col gap-3.5 overflow-y-auto px-6 pt-4 pb-6"
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Chip>{selected.name}</Chip>
          <span className="font-mono text-[12px] text-text-3">
            {selected.durationLabel}
          </span>
        </div>
        <Button variant="ghost" size="sm" onClick={() => setSelected(null)}>
          Andere Vorlage
        </Button>
      </div>

      {showProtoWarning && (
        <div className="relative rounded-card bg-bernstein/10 p-3.5 shadow-[inset_0_0_0_1px_rgb(255_196_90/0.35)]">
          <p className="text-body font-semibold text-bernstein">
            Erst prüfen, ob es jemand will?
          </p>
          <p className="mt-1 text-meta text-text-2">
            Für diese Idee gibt es noch keinen stützenden Beleg zu einer „Wollen
            sie es?“-Annahme und die riskanteste Annahme ist nicht technisch.
            Ein 48-Stunden-Prototyp ist schnell gebaut – aber oft teurer als 5
            Gespräche.
          </p>
          <label className="mt-2.5 flex cursor-pointer items-center gap-2 text-meta font-medium text-text">
            <input
              type="checkbox"
              checked={overrideWarning}
              onChange={(e) => setOverrideWarning(e.target.checked)}
              className="size-4 accent-bernstein"
            />
            Verstanden, trotzdem mit dem Prototyp starten
          </label>
        </div>
      )}

      {selected.notice && (
        <div className="rounded-card bg-fill-1 p-3 text-meta text-text-2 shadow-[inset_0_0_0_1px_rgb(255_196_90/0.28)]">
          {selected.notice}
        </div>
      )}

      <div className="flex flex-col gap-1.5">
        <label
          htmlFor="exp-hypothesis"
          className="text-eyebrow font-medium text-text-3"
        >
          Hypothese („Mindestens X % von Y tun Z“)
        </label>
        <Textarea
          id="exp-hypothesis"
          value={hypothesis}
          onChange={(e) => setHypothesis(e.target.value)}
          required
          className="min-h-[60px]"
        />
      </div>

      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div className="flex flex-col gap-1.5">
          <label
            htmlFor="exp-metric"
            className="text-eyebrow font-medium text-text-3"
          >
            Messgröße
          </label>
          <Input
            id="exp-metric"
            value={metric}
            onChange={(e) => setMetric(e.target.value)}
            required
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <label
            htmlFor="exp-due"
            className="text-eyebrow font-medium text-text-3"
          >
            Zeitbox bis
          </label>
          <Input
            id="exp-due"
            type="date"
            value={dueOn}
            onChange={(e) => setDueOn(e.target.value)}
          />
        </div>
      </div>

      <div className="flex flex-col gap-1.5">
        <label
          htmlFor="exp-threshold"
          className="text-eyebrow font-medium text-text-3"
        >
          Erfolgsschwelle (wird beim Start festgeschrieben)
        </label>
        <Input
          id="exp-threshold"
          value={threshold}
          onChange={(e) => setThreshold(e.target.value)}
          required
        />
      </div>

      {idea.assumptions.length > 0 && (
        <div className="flex flex-col gap-1.5">
          <span className="text-eyebrow font-medium text-text-3">
            Geprüfte Annahmen
          </span>
          <div className="flex flex-col gap-1.5">
            {idea.assumptions
              .filter((a) => a.state === "offen" || a.state === "wird_geprueft")
              .map((a) => {
                const checked = assumptionIds.includes(a.id);
                return (
                  <label
                    key={a.id}
                    className="glass-tile flex cursor-pointer items-center gap-2.5 rounded-[12px] px-3 py-2 text-meta text-text"
                  >
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() =>
                        setAssumptionIds((prev) =>
                          checked
                            ? prev.filter((id) => id !== a.id)
                            : [...prev, a.id],
                        )
                      }
                      className="size-4 accent-strom"
                    />
                    <span className="min-w-0 flex-1">{a.statement}</span>
                    {a.isRiskiest && (
                      <Chip tone="danger" className="h-5 px-2 text-[11px]">
                        Riskanteste
                      </Chip>
                    )}
                  </label>
                );
              })}
          </div>
        </div>
      )}

      <div className="glass-tile rounded-card p-3">
        <p className="mb-2 text-eyebrow font-medium text-text-3">
          Aufgaben, die angelegt werden ({selected.steps.length})
        </p>
        <ul className="flex flex-col gap-1.5 text-meta">
          {selected.steps.map((step) => (
            <li
              key={`${step.dayOffset}-${step.title}`}
              className="flex items-baseline gap-2 text-text-2"
            >
              <span className="font-mono text-[11.5px] text-text-3">
                +{step.dayOffset}T
              </span>
              <span className="min-w-0 flex-1 break-words text-text">
                {step.title}
              </span>
              <span className="shrink-0 text-[12px] text-text-3">
                {playbookAssigneeLabel[step.defaultAssignee]}
              </span>
            </li>
          ))}
        </ul>
      </div>

      <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
        <Button variant="ghost" onClick={close}>
          Abbrechen
        </Button>
        <Button
          type="submit"
          variant="primary"
          disabled={
            busy ||
            !hypothesis.trim() ||
            !threshold.trim() ||
            (showProtoWarning && !overrideWarning)
          }
        >
          Experiment starten
        </Button>
      </div>
    </form>
  );
}
