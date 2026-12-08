import type { ReactNode } from "react";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconChevron } from "../ui/icons";
import { duration, type Finding } from "./model";

export function TimeSection({
  title,
  children,
  action,
  className,
}: {
  title?: string;
  children: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <section
      className={cx(
        "glass-tile rounded-panel border border-line p-4 sm:p-5",
        className,
      )}
    >
      {(title || action) && (
        <div className="mb-3.5 flex flex-wrap items-center justify-between gap-2">
          {title && <h2 className="text-title font-semibold">{title}</h2>}
          {action}
        </div>
      )}
      {children}
    </section>
  );
}
export function PeriodNav({
  label,
  onBack,
  onNext,
  onToday,
  todayLabel = "Heute",
}: {
  label: string;
  onBack: () => void;
  onNext: () => void;
  onToday?: () => void;
  todayLabel?: string;
}) {
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-1">
      <Button
        size="sm"
        variant="ghost"
        square
        aria-label="Zurück"
        icon={<IconChevron className="rotate-90" size={16} />}
        onClick={onBack}
      />
      <span className="px-1 text-[14px] font-semibold text-text">{label}</span>
      <Button
        size="sm"
        variant="ghost"
        square
        aria-label="Weiter"
        icon={<IconChevron className="-rotate-90" size={16} />}
        onClick={onNext}
      />
      {onToday && (
        <Button size="sm" variant="ghost" onClick={onToday}>
          {todayLabel}
        </Button>
      )}
    </div>
  );
}
export function CapacityBar({
  seconds,
  capacity,
}: {
  seconds: number;
  capacity: number;
}) {
  const ratio = capacity ? Math.min(1, seconds / capacity) : 0;
  return (
    <div
      className="h-1.5 overflow-hidden rounded-full bg-fill-3"
      role="progressbar"
      aria-label="Zeit im Verhältnis zur Kapazität"
      aria-valuenow={Math.round(100 * ratio)}
      aria-valuemin={0}
      aria-valuemax={100}
    >
      <div
        className="h-full rounded-full bg-strom"
        style={{ width: `${100 * ratio}%` }}
      />
    </div>
  );
}
export function Quiet({ children }: { children: ReactNode }) {
  return <p className="py-4 text-meta text-text-2">{children}</p>;
}

export function findingText({ kind, numbers, date }: Finding) {
  const time = duration(Number(numbers.seconds ?? 0));
  switch (kind) {
    case "overlap":
      return `Zwei Einträge überschneiden sich um ${Number(numbers.seconds) < 60 ? `${numbers.seconds} Sek.` : `${time} Std.`}`;
    case "long_entry":
      return `Ein Eintrag dauert ${time} Std. (über 10 Std.)`;
    case "long_timer":
      return `Der Timer läuft seit ${time} Std. (über 12 Std.)`;
    case "missing_day":
      return `Keine Zeit erfasst am ${date ?? "Arbeitstag"}`;
    case "long_day":
      return `${time} Std. an einem Tag (über 10 Std.)`;
    case "low_capacity":
      return `${time} von ${duration(Number(numbers.capacitySeconds))} Std. an einem Arbeitstag`;
    case "billable_without_description":
      return "Abrechenbare Zeit ohne Beschreibung";
    case "archived_project":
      return "Zeit auf einem archivierten Projekt";
    case "trashed_task":
      return "Zeit auf einer Aufgabe im Papierkorb";
    case "late_change":
      return `Eintrag ${numbers.lateDays} Tage später erfasst oder geändert`;
    case "changed_after_approval":
      return "Eintrag nach der Wochenfreigabe geändert";
    case "changed_after_invoice":
      return `Eintrag nach Rechnung ${numbers.invoiceRef} geändert`;
    case "duplicate":
      return `${numbers.count} identische Einträge`;
    case "weekend":
      return `${time} Std. am Wochenende`;
    case "task_over_weight":
      return `${time} Std. auf einer Aufgabe (Richtwert ${duration(Number(numbers.thresholdSeconds))} Std.)`;
    case "after_done":
      return `${time} Std. nach Erledigung der Aufgabe erfasst`;
    case "agent_written":
      return "Zeit von einem Agenten erfasst";
  }
}
