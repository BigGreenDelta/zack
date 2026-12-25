import { formatDate, type Language } from "@zack/i18n";
import { useId, useSyncExternalStore } from "react";
import { type PlainKey, useLanguage, useT } from "../i18n";
import { cx } from "../ui/cx";

/** Days until a token for a bot ends; null for an ordinary token. */
export type TokenDays = number | null;
const spans: [number, PlainKey][] = [
  [30, "botToken.month"],
  [90, "botToken.quarter"],
  [365, "botToken.year"],
];

/** "Everything I may do", or only the inbox with an end date. */
export function TokenScope({
  value,
  onChange,
}: {
  value: TokenDays;
  onChange: (next: TokenDays) => void;
}) {
  const t = useT();
  const name = useId();
  return (
    <fieldset className="flex flex-col gap-2 pb-2">
      <legend className="sr-only">{t("botToken.scope")}</legend>
      {(["all", "inbox"] as const).map((scope) => (
        <label
          key={scope}
          className="flex items-start gap-3 rounded-card bg-fill-1 px-3 py-2.5 has-checked:bg-fill-3"
        >
          <input
            type="radio"
            name={name}
            checked={(value === null) === (scope === "all")}
            onChange={() => onChange(scope === "all" ? null : 90)}
            className="mt-1 accent-[var(--color-strom)]"
          />
          <span className="min-w-0">
            <span className="block text-body text-text">
              {t(scope === "all" ? "botToken.all" : "botToken.inbox")}
            </span>
            <span className="block text-meta text-text-2">
              {t(
                scope === "all" ? "botToken.allDetail" : "botToken.inboxDetail",
              )}
            </span>
          </span>
        </label>
      ))}
      {value !== null && (
        <fieldset className="flex flex-wrap items-center gap-2 px-3">
          <legend className="contents">
            <span className="text-meta text-text-2">{t("botToken.ends")}</span>
          </legend>
          <div className="segmented">
            {spans.map(([days, label]) => (
              <button
                key={days}
                type="button"
                aria-pressed={value === days}
                onClick={() => onChange(days)}
                className="segment px-3 text-meta outline-none focus-visible:outline-solid"
              >
                {t(label)}
              </button>
            ))}
          </div>
        </fieldset>
      )}
    </fieldset>
  );
}

/** The day and the hour a token ends, where the reader is. */
export const tokenEndTime = (
  language: Language,
  expiresAt: string,
  zone?: Intl.DateTimeFormatOptions,
) =>
  formatDate(language, expiresAt, {
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
    ...zone,
  });
const never = () => () => {};
/** The server does not know the reader's time zone, so it writes UTC. */
export function useTokenEnd(expiresAt: string | undefined) {
  const language = useLanguage();
  const text = (zone?: Intl.DateTimeFormatOptions) =>
    expiresAt ? tokenEndTime(language, expiresAt, zone) : "";
  return useSyncExternalStore(
    never,
    () => text(),
    () => text({ timeZone: "UTC", timeZoneName: "short" }),
  );
}

/** Under the name of a token for a bot: what it covers and when it ends. */
export function TokenEnd({ expiresAt }: { expiresAt: string }) {
  const t = useT();
  const date = useTokenEnd(expiresAt);
  const ended = Date.parse(expiresAt) <= Date.now();
  return (
    <span
      className={cx(
        "block text-[12px] whitespace-normal",
        ended ? "text-glut-ink" : "text-text-3",
      )}
      suppressHydrationWarning
    >
      {t(ended ? "botToken.ended" : "botToken.until", {
        date,
      })}
    </span>
  );
}
