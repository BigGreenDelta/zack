import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { errorText, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import type { Project } from "../tasks/model";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import { useTimeSettings, useTimeWrite } from "./actions";
import { decimal, money } from "./model";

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

function _statusBarColor(status: "ok" | "warn75" | "warn90" | "over100") {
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
