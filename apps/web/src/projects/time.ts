export const DAY = 86_400_000;

/**
 * Parses a server timestamp. Postgres sends `2026-12-07 18:10:49.75+00`,
 * which Safari does not read; this normalizes it to ISO 8601.
 */
export function toDate(at: string | Date) {
  if (at instanceof Date) return at;
  return new Date(at.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00"));
}

export function ageDays(at: string | Date, now = new Date()) {
  return (now.getTime() - toDate(at).getTime()) / DAY;
}

/**
 * How current a piece of information is. Old information must not look as
 * fresh as new information: `aging` dims, `stale` dims and says so.
 */
export type Freshness = "fresh" | "aging" | "stale";
export function freshness(at: string | Date, now = new Date()): Freshness {
  const days = ageDays(at, now);
  if (days < 7) return "fresh";
  if (days < 30) return "aging";
  return "stale";
}

const relative = new Intl.RelativeTimeFormat("de-DE", { numeric: "auto" });

/** "gerade eben", "vor 5 Minuten", "gestern", "vor 3 Tagen", "vor 2 Monaten". */
export function ago(at: string | Date, now = new Date()) {
  const seconds = (toDate(at).getTime() - now.getTime()) / 1000;
  const minutes = seconds / 60;
  const hours = minutes / 60;
  const days = hours / 24;
  if (Math.abs(seconds) < 60) return "gerade eben";
  if (Math.abs(minutes) < 60)
    return relative.format(Math.round(minutes), "minute");
  if (Math.abs(hours) < 24) return relative.format(Math.round(hours), "hour");
  if (Math.abs(days) < 30) return relative.format(Math.round(days), "day");
  if (Math.abs(days) < 365)
    return relative.format(Math.round(days / 30.4), "month");
  return relative.format(Math.round(days / 365), "year");
}

/** A silence as words: "2 Wochen", "3 Monate", "1 Jahr". */
export function spanLabel(days: number) {
  if (days < 60) {
    const weeks = Math.round(days / 7);
    return weeks === 1 ? "1 Woche" : `${weeks} Wochen`;
  }
  if (days < 365) return `${Math.round(days / 30.4)} Monate`;
  const years = Math.round(days / 365);
  return years === 1 ? "1 Jahr" : `${years} Jahre`;
}

/** The same span after "seit": "seit 3 Wochen", "seit 4 Monaten", "seit 1 Jahr". */
export function sinceLabel(days: number) {
  if (days < 60) return spanLabel(days);
  if (days < 365) return `${Math.round(days / 30.4)} Monaten`;
  const years = Math.round(days / 365);
  return years === 1 ? "1 Jahr" : `${years} Jahren`;
}

const dayMonth = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "short",
});
const dayMonthYear = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "short",
  year: "numeric",
});
/** "4. Dez." this year, "14. Apr. 2025" otherwise. */
export function shortDate(at: string | Date, now = new Date()) {
  const date = toDate(at);
  return date.getFullYear() === now.getFullYear()
    ? dayMonth.format(date)
    : dayMonthYear.format(date);
}

const clock = new Intl.DateTimeFormat("de-DE", {
  hour: "2-digit",
  minute: "2-digit",
});
export const clockTime = (at: string | Date) => clock.format(toDate(at));
