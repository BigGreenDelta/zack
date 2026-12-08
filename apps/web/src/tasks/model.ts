import type { OpInput, OpOutput } from "@zack/core";

export type TaskCard = OpOutput<"task.list">[number];
export type TaskDetail = OpOutput<"task.get">;
export type TaskFilter = OpInput<"task.list">;
export type Status = TaskCard["status"];
export type Weight = TaskCard["weight"];
export type Priority = TaskCard["priority"];
export type Side = NonNullable<TaskCard["side"]>;
export type Actor = OpOutput<"actor.list">[number];
export type Project = OpOutput<"project.list">[number];
export type Tier = Project["tier"];

export const openStatuses: Status[] = [
  "draft",
  "backlog",
  "todo",
  "doing",
  "review",
];

export const statusLabel: Record<Status, string> = {
  draft: "Entwurf",
  backlog: "Backlog",
  todo: "Offen",
  doing: "In Arbeit",
  review: "Wartet auf Freigabe",
  done: "Erledigt",
  trash: "Papierkorb",
};
export const statusShortLabel: Record<Status, string> = {
  ...statusLabel,
  review: "Freigabe",
};
export const weightLabel: Record<Weight, string> = {
  big: "Groß",
  hard: "Schwer",
  easy: "Leicht",
};
export const weightHint: Record<Weight, string> = {
  big: "Mensch schließt ab",
  hard: "Mensch",
  easy: "Agent",
};
export const priorityLabel: Record<Priority, string> = {
  high: "Hoch",
  mid: "Mittel",
  low: "Niedrig",
};
export const sideLabel: Record<Side, string> = {
  sales: "Sales",
  produkt: "Produkt",
};
export const tierLabel: Record<Tier, string> = {
  firma: "Firma",
  produkt: "Produkte",
  beratung: "Beratung",
};
export const tiers: Tier[] = ["firma", "produkt", "beratung"];

export const taskId = (num: number) => `Z-${num}`;

/** Local calendar date as YYYY-MM-DD. */
export function isoDate(date: Date) {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}
export function addDays(date: Date, days: number) {
  const next = new Date(date);
  next.setDate(next.getDate() + days);
  return next;
}

const weekday = new Intl.DateTimeFormat("de-DE", { weekday: "short" });
const dayMonth = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "short",
});

/** "Heute", "Morgen", "Fr", "12. Jan." for a YYYY-MM-DD date. */
export function dueLabel(due: string, now = new Date()) {
  const today = isoDate(now);
  if (due === today) return "Heute";
  if (due === isoDate(addDays(now, 1))) return "Morgen";
  if (due === isoDate(addDays(now, -1))) return "Gestern";
  const date = new Date(`${due}T12:00:00`);
  const days = Math.round((date.getTime() - now.getTime()) / 86_400_000);
  if (days > 0 && days < 7) return weekday.format(date);
  return dayMonth.format(date);
}

/** Whole days until a timestamp, rounded up; 0 means today or past. */
export function daysLeft(at: string, now = new Date()) {
  return Math.max(
    0,
    Math.ceil((new Date(at).getTime() - now.getTime()) / 86_400_000),
  );
}

/** Planned for a later day: not part of today's list until that day. */
export function plannedLater(task: Pick<TaskCard, "plannedOn">, today: string) {
  return !!task.plannedOn && task.plannedOn > today;
}

/** Explicit German consequence for a backlog task's expiry countdown. */
export function expiryPhrase(days: number) {
  if (days <= 0) return "Heute in den Papierkorb";
  if (days === 1) return "Morgen in den Papierkorb";
  return `In ${days} Tagen in den Papierkorb`;
}

/** Human-readable duration ("8h 15m", "45m") that never reads like a clock time. */
export function humanDuration(seconds = 0) {
  const total = Math.max(0, Math.floor(seconds));
  if (total === 0) return "0m";
  if (total < 60) return "< 1m";
  const mins = Math.floor(total / 60);
  const hours = Math.floor(mins / 60);
  const rem = mins % 60;
  if (hours === 0) return `${rem}m`;
  return rem === 0 ? `${hours}h` : `${hours}h ${rem}m`;
}

/** The next upcoming weekday planning target: Friday on Mon–Thu, Monday on Fri–Sun. */
export function nextPlanDay(now = new Date()) {
  const day = now.getDay();
  if (day >= 1 && day <= 4) {
    const target = addDays(now, 5 - day);
    return {
      label: "Für Freitag einplanen",
      short: "Freitag",
      date: isoDate(target),
    };
  }
  const offset = (8 - day) % 7 || 7;
  const target = addDays(now, offset);
  return {
    label: "Für Montag einplanen",
    short: "Montag",
    date: isoDate(target),
  };
}

const relative = new Intl.RelativeTimeFormat("de-DE", { numeric: "auto" });
/** "vor 5 Minuten", "gestern", "vor 3 Monaten". */
export function timeAgo(at: string, now = new Date()) {
  const seconds = (new Date(at).getTime() - now.getTime()) / 1000;
  const steps: [Intl.RelativeTimeFormatUnit, number][] = [
    ["second", 60],
    ["minute", 60],
    ["hour", 24],
    ["day", 30],
    ["month", 12],
    ["year", Number.POSITIVE_INFINITY],
  ];
  let value = seconds;
  for (const [unit, size] of steps) {
    if (Math.abs(value) < size) {
      if (unit === "second") return "gerade eben";
      return relative.format(Math.round(value), unit);
    }
    value /= size;
  }
  return "";
}
