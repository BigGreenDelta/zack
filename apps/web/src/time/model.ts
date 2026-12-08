import type { OpOutput } from "@zack/core";
import { toDate } from "../projects/time";

export type Entry = OpOutput<"time.list">["entries"][number];
export type Timesheet = OpOutput<"time.week">;
export type TimeSettings = OpOutput<"time.settings">;
export type Finding = OpOutput<"time.audit">["findings"][number];
export type Range = { from: string; to: string };

export const defaultZone = "Europe/Berlin";
const dateFormatter = new Map<string, Intl.DateTimeFormat>();
function parts(at: Date | string | number, zone: string) {
  let formatter = dateFormatter.get(zone);
  if (!formatter) {
    formatter = new Intl.DateTimeFormat("sv-SE", {
      timeZone: zone,
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hourCycle: "h23",
    });
    dateFormatter.set(zone, formatter);
  }
  return formatter
    .format(typeof at === "string" ? toDate(at) : new Date(at))
    .replace(" ", "T");
}
export function localDate(
  at: Date | string | number = new Date(),
  zone = defaultZone,
) {
  return parts(at, zone).slice(0, 10);
}
export function localInput(at: string, zone: string) {
  return parts(at, zone).slice(0, 16);
}
export function clockTime(at: string, zone: string) {
  return parts(at, zone).slice(11, 16);
}
export function dateTime(
  local: string,
  zone: string,
  { later = false, shiftPastGap = false } = {},
) {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2})?$/.test(local))
    throw new Error("Gib ein Datum mit Uhrzeit ein.");
  const clock = local.length === 16 ? `${local}:00` : local;
  const utc = Date.parse(`${clock}Z`);
  if (!Number.isFinite(utc)) throw new Error("Gib ein gültiges Datum ein.");
  const offsets = [utc - 86400000, utc, utc + 86400000].map(
    (at) => Date.parse(`${parts(at, zone)}Z`) - at,
  );
  const possible = offsets.map((offset) => utc - offset);
  const candidates = possible.filter((at) => parts(at, zone) === clock);
  if (!candidates.length && shiftPastGap)
    candidates.push(...possible.filter((at) => parts(at, zone) > clock));
  if (!candidates.length)
    throw new Error("Diese Uhrzeit gibt es wegen der Zeitumstellung nicht.");
  return new Date(
    later ? Math.max(...candidates) : Math.min(...candidates),
  ).toISOString();
}
export const plusDays = (date: string, days: number) =>
  new Date(Date.parse(date) + days * 86400000).toISOString().slice(0, 10);
export const weekday = (date: string) => new Date(date).getUTCDay() || 7;
export const monday = (date: string) => plusDays(date, 1 - weekday(date));
export function weekNumber(date: string) {
  const thursday = plusDays(monday(date), 3);
  return (
    Math.floor(
      (Date.parse(thursday) - Date.parse(`${thursday.slice(0, 4)}-01-01`)) /
        604800000,
    ) + 1
  );
}
const shortDay = new Intl.DateTimeFormat("de-DE", {
  timeZone: "UTC",
  day: "numeric",
  month: "short",
  year: "numeric",
});
const fullDay = new Intl.DateTimeFormat("de-DE", {
  timeZone: "UTC",
  weekday: "long",
  day: "numeric",
  month: "short",
});
export function dayLabel(day: string, full = false) {
  return (full ? fullDay : shortDay).format(new Date(day));
}
const pad = (n: number) => String(n).padStart(2, "0");
export function duration(seconds = 0, live = false) {
  const value = Math.max(0, Math.floor(seconds));
  return `${Math.floor(value / 3600)}:${pad(Math.floor(value / 60) % 60)}${live ? `:${pad(value % 60)}` : ""}`;
}
export function durationInput(value: string) {
  const clean = value.trim();
  return /^\d+[,.]\d+$/.test(clean) ? `${clean}h` : clean;
}
const germanHours = new Intl.NumberFormat("de-DE", {
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});
const currencyFormats = new Map<string, Intl.NumberFormat>();
export const decimal = (seconds: number) => germanHours.format(seconds / 3600);
export function money(cents: number, currency = "EUR") {
  let formatter = currencyFormats.get(currency);
  if (!formatter) {
    formatter = new Intl.NumberFormat("de-DE", { style: "currency", currency });
    currencyFormats.set(currency, formatter);
  }
  return formatter.format(cents / 100);
}
export const entryLabel = (entry: Entry) =>
  entry.description ||
  entry.task?.title ||
  entry.project?.name ||
  "Ohne Projekt";
export const weekLabels = {
  open: "Offen",
  submitted: "Eingereicht",
  approved: "Freigegeben",
  rejected: "Zurückgegeben",
};
export function freezeReason(
  entry: Entry,
  config: TimeSettings | undefined,
  zone: string,
  approvedWeeks: string[] = [],
) {
  const first = localDate(entry.startedAt, zone);
  const last = localDate(
    entry.endedAt ? Date.parse(entry.endedAt) - 1 : Date.now(),
    zone,
  );
  const week =
    entry.week?.state === "approved"
      ? entry.week.week
      : approvedWeeks.find(
          (week) => first <= plusDays(week, 6) && last >= week,
        );
  const label = entry.invoiceRef
    ? `Abgerechnet · ${entry.invoiceRef}. Zum Bearbeiten Abrechnung aufheben.`
    : config?.lockedUntil && first <= config.lockedUntil
      ? `Gesperrt bis ${dayLabel(config.lockedUntil)}. Zum Bearbeiten Sperrdatum ändern.`
      : week
        ? `Freigegeben · KW ${weekNumber(week)}. Zum Bearbeiten Woche wieder öffnen.`
        : null;
  return { label, frozen: Boolean(label) };
}

export function previewDuration(value: string) {
  const clean = durationInput(value);
  if (!clean) return 0;
  if (/^\d+:[0-5]\d(?::[0-5]\d)?$/.test(clean)) {
    const [hours, minutes, seconds = 0] = clean.split(":").map(Number);
    return hours * 3600 + minutes * 60 + seconds;
  }
  const match = /^(\d+(?:[.,]\d+)?)\s*([hm]?)$/i.exec(clean);
  if (!match) return null;
  const seconds =
    Number(match[1].replace(",", ".")) *
    (match[2].toLowerCase() === "h" ? 3600 : 60);
  return seconds <= 366 * 86400 ? Math.round(seconds) : null;
}

export function gridMove(row: number, col: number, key: string, rows: number) {
  const step = {
    ArrowRight: [0, 1],
    ArrowLeft: [0, -1],
    ArrowDown: [1, 0],
    ArrowUp: [-1, 0],
  }[key];
  if (!step || !rows) return null;
  return {
    row: Math.min(rows - 1, Math.max(0, row + step[0])),
    col: Math.min(6, Math.max(0, col + step[1])),
  };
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
      return `Eintrag ${numbers.lateDays} ${numbers.lateDays === 1 ? "Tag" : "Tage"} später erfasst oder geändert`;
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
