import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import type { InboxItem } from "../inbox/model";
import { errorText, opQuery } from "../lib/api";
import { useMe, useProjects } from "../shell/data";
import type { Project } from "../tasks/model";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import { IconClock } from "../ui/icons";
import { toast } from "../ui/Toast";
import { useTimeSettings, useTimeWrite } from "./actions";
import { decimal, money } from "./model";
import { Quiet, TimeSection } from "./ui";

const monthNameFormat = new Intl.DateTimeFormat("de-DE", {
  month: "long",
  timeZone: "UTC",
});

function monthLabel(period: string) {
  if (period === "total") return "Gesamt";
  const parsed = Date.parse(`${period}-01T00:00:00Z`);
  if (!Number.isFinite(parsed)) return period;
  return `im ${monthNameFormat.format(new Date(parsed))}`;
}

function statusBarColor(status: "ok" | "warn75" | "warn90" | "over100") {
  if (status === "over100") return "bg-glut";
  if (status === "warn90") return "bg-bernstein";
  return "bg-strom";
}

function parseCents(raw: string) {
  if (!raw.trim()) return null;
  if (!/^\d+(?:[,.]\d{1,2})?$/.test(raw.trim())) {
    throw new Error(
      "Gib einen Betrag mit höchstens zwei Nachkommastellen ein.",
    );
  }
  return Math.round(Number(raw.replace(",", ".")) * 100);
}

export function BudgetOverview({ today }: { today: string }) {
  const me = useMe();
  const projects = useProjects();
  const month = today.slice(0, 7);
  const query = useQuery(opQuery("time.budgets", { month }));
  const [editingSlug, setEditingSlug] = useState<string | null>(null);
  const items = query.data?.projects ?? [];
  const editingProject = editingSlug
    ? projects.bySlug.get(editingSlug)
    : undefined;

  return (
    <TimeSection title="Budgets">
      {query.isPending && <Quiet>Budgets werden geladen …</Quiet>}
      {!query.isPending && !items.length && (
        <Quiet>Noch kein Projektbudget eingerichtet.</Quiet>
      )}
      <div className="space-y-3">
        {items.map((item) => {
          const percent = Math.max(
            item.hoursPercent ?? 0,
            item.moneyPercent ?? 0,
          );
          const barWidth = Math.min(100, Math.round(percent));
          const over = item.status === "over100";
          return (
            <div
              key={item.id}
              className={`space-y-2 rounded-card border p-3.5 ${over ? "border-glut/60" : "border-line"}`}
            >
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <div className="min-w-0">
                  <Link
                    to="/projekte/$slug"
                    params={{ slug: item.slug }}
                    className="font-semibold text-text hover-fine:text-strom"
                  >
                    {item.name}
                  </Link>{" "}
                  <span className="font-mono text-meta text-text-2">
                    · {Math.round(percent)} %
                  </span>
                  {item.monthly && (
                    <span className="text-[12px] text-text-3">
                      {" "}
                      · {monthLabel(item.period)}
                    </span>
                  )}
                </div>
                <div className="flex items-center gap-2">
                  <span className="font-mono text-meta text-text-2">
                    {item.budgetMinutes != null &&
                      `${decimal(item.usedSeconds)} von ${decimal(item.budgetMinutes * 60)} Std.`}
                    {item.budgetMinutes != null && item.budgetCents != null
                      ? " · "
                      : ""}
                    {item.budgetCents != null &&
                      item.usedCents != null &&
                      `${money(item.usedCents, item.currency)} von ${money(item.budgetCents, item.currency)}`}
                  </span>
                  {me.role === "owner" && (
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => setEditingSlug(item.slug)}
                    >
                      Anpassen
                    </Button>
                  )}
                </div>
              </div>
              <div
                className="h-1.5 overflow-hidden rounded-full bg-fill-3"
                role="progressbar"
                aria-label={`Budgetverbrauch ${item.name}`}
                aria-valuenow={barWidth}
                aria-valuemin={0}
                aria-valuemax={100}
              >
                <div
                  className={`h-full rounded-full ${statusBarColor(item.status)}`}
                  style={{ width: `${barWidth}%` }}
                />
              </div>
              {item.alerts.length > 0 && (
                <p className="text-[12px] text-text-3">
                  Warnungen gesendet:{" "}
                  {item.alerts
                    .map(
                      (a) =>
                        `${a.threshold} % (${a.unit === "hours" ? "Stunden" : "Betrag"})`,
                    )
                    .join(", ")}
                </p>
              )}
            </div>
          );
        })}
      </div>
      <Dialog
        open={Boolean(editingProject)}
        onOpenChange={(open) => {
          if (!open) setEditingSlug(null);
        }}
        title={
          editingProject
            ? `Budget · ${editingProject.name}`
            : "Projektbudget anpassen"
        }
      >
        {editingProject && (
          <BudgetEditor
            project={editingProject}
            onDone={() => setEditingSlug(null)}
          />
        )}
      </Dialog>
    </TimeSection>
  );
}

export function ProjectBudgetBadge({ project }: { project: Project }) {
  const me = useMe();
  const [open, setOpen] = useState(false);
  const query = useQuery(opQuery("time.budgets", { project: project.slug }));
  const item = query.data?.projects[0];
  const hasBudget =
    project.budgetMinutes != null || project.budgetCents != null;
  return (
    <div className="mt-2 space-y-2 border-t border-line pt-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2 text-meta">
        <span className="text-text-2">
          {hasBudget && item ? (
            <>
              {item.monthly
                ? `Monatsbudget (${monthLabel(item.period)})`
                : "Gesamtbudget"}
              {item.budgetCents != null && item.usedCents != null
                ? ` · ${money(item.usedCents, item.currency)} von ${money(item.budgetCents, item.currency)}`
                : ""}
              {item.hoursPercent != null
                ? ` · ${Math.round(item.hoursPercent)} %`
                : item.moneyPercent != null
                  ? ` · ${Math.round(item.moneyPercent)} %`
                  : ""}
            </>
          ) : (
            "Kein Geld- oder Monatsbudget"
          )}
        </span>
        {me.role === "owner" && (
          <Button size="sm" variant="ghost" onClick={() => setOpen(true)}>
            Budget bearbeiten
          </Button>
        )}
      </div>
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title={`Budget · ${project.name}`}
      >
        {open && (
          <BudgetEditor project={project} onDone={() => setOpen(false)} />
        )}
      </Dialog>
    </div>
  );
}

function BudgetEditor({
  project,
  onDone,
}: {
  project: Project;
  onDone: () => void;
}) {
  const { config } = useTimeSettings();
  const currency = config?.currency ?? "EUR";
  const [hours, setHours] = useState(
    project.budgetMinutes == null ? "" : decimal(project.budgetMinutes * 60),
  );
  const [amount, setAmount] = useState(
    project.budgetCents == null
      ? ""
      : (project.budgetCents / 100).toFixed(2).replace(".", ","),
  );
  const [monthly, setMonthly] = useState(project.budgetMonthly);
  const [error, setError] = useState("");
  const { write, busy } = useTimeWrite();
  const idHours = useId();
  const idAmount = useId();

  async function submit(event: FormEvent) {
    event.preventDefault();
    setError("");
    try {
      const cleanHours = hours.trim().replace(",", ".");
      if (cleanHours && !/^\d+(?:\.\d+)?$/.test(cleanHours)) {
        throw new Error("Gib das Stundenbudget als Zahl ein.");
      }
      await write(
        "project.update",
        {
          slug: project.slug,
          budgetMinutes: cleanHours
            ? Math.round(Number(cleanHours) * 60)
            : null,
          budgetCents: parseCents(amount),
          budgetMonthly: monthly,
        },
        "Projektbudget gespeichert",
      );
      onDone();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <form className="space-y-3 p-5" onSubmit={(event) => void submit(event)}>
      <label htmlFor={idHours} className="time-field">
        Stundenbudget (Std.)
        <Input
          id={idHours}
          inputMode="decimal"
          placeholder="z. B. 40"
          value={hours}
          onChange={(event) => setHours(event.target.value)}
        />
      </label>
      <label htmlFor={idAmount} className="time-field">
        Geldbudget ({currency})
        <Input
          id={idAmount}
          inputMode="decimal"
          placeholder="z. B. 4000,00"
          value={amount}
          onChange={(event) => setAmount(event.target.value)}
        />
      </label>
      <label className="time-toggle">
        <input
          type="checkbox"
          checked={monthly}
          onChange={(event) => setMonthly(event.target.checked)}
        />{" "}
        Monatlich zurücksetzen (Retainer)
      </label>
      <p className="text-[12px] text-text-3">
        Warnungen gehen einmalig bei 75 %, 90 % und 100 % an den Inhaber.
      </p>
      <FieldMessage>{error}</FieldMessage>
      <div className="flex flex-wrap gap-2">
        <Button type="submit" variant="primary" disabled={busy}>
          Speichern
        </Button>
        <Button type="button" variant="ghost" onClick={onDone}>
          Abbrechen
        </Button>
      </div>
    </form>
  );
}

export function BudgetInboxLines({ items }: { items: InboxItem[] }) {
  const { write, busy } = useTimeWrite();
  const alerts = items.filter((item) => item.kind === "time_budget");
  if (!alerts.length) return null;
  return (
    <section aria-label="Budgetwarnungen" className="my-3 space-y-2.5">
      {alerts.map((item) => {
        const meta = (item.meta ?? {}) as {
          projectSlug?: string;
          projectName?: string;
          threshold?: number;
          percent?: number;
          period?: string;
          unit?: "hours" | "money";
          usedValue?: number;
          limitValue?: number;
          currency?: string;
        };
        const over = (meta.threshold ?? 0) >= 100;
        return (
          <article
            key={item.id}
            className={`glass-tile flex flex-wrap items-start gap-3 rounded-panel border p-4 ${over ? "border-glut/55" : "border-bernstein/45"}`}
          >
            <span className={`mt-1 ${over ? "text-glut" : "text-bernstein"}`}>
              <IconClock size={18} />
            </span>
            <div className="min-w-0 flex-1">
              <h2 className="text-title font-semibold">
                {item.title ?? "Projektbudget erreicht"}
              </h2>
              <p className="text-meta text-text-2">
                {meta.unit === "money" &&
                meta.usedValue != null &&
                meta.limitValue != null
                  ? `${money(meta.usedValue, meta.currency)} von ${money(meta.limitValue, meta.currency)}`
                  : meta.usedValue != null && meta.limitValue != null
                    ? `${decimal(meta.usedValue)} von ${decimal(meta.limitValue)} Std.`
                    : `${meta.percent ?? meta.threshold ?? 0} % verbraucht`}
                {meta.period && meta.period !== "total"
                  ? ` · ${monthLabel(meta.period)}`
                  : ""}
              </p>
              <div className="mt-2 flex flex-wrap items-center gap-2">
                {meta.projectSlug && (
                  <Link
                    to="/projekte/$slug"
                    params={{ slug: meta.projectSlug }}
                    className="inline-flex min-h-10 items-center text-meta font-semibold text-strom"
                  >
                    Projekt öffnen
                  </Link>
                )}
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={busy}
                  onClick={() => {
                    void write(
                      "inbox.clear",
                      { id: item.id, action: "read" },
                      "Budgetwarnung gelesen",
                    ).catch((err) => toast.error(errorText(err)));
                  }}
                >
                  Gelesen
                </Button>
              </div>
            </div>
          </article>
        );
      })}
    </section>
  );
}
