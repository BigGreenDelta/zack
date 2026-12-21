import { parseNaturalDate } from "@zack/core/parse-date";
import { formatDate, type Language } from "@zack/i18n";
import {
  type KeyboardEvent,
  type ReactElement,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { type PlainKey, useLanguage, useT } from "../i18n";
import { pass, useScope, useShortcut } from "../keyboard/registry";
import { cx } from "../ui/cx";
import { Kbd } from "../ui/Kbd";
import { menuItem, Popover } from "../ui/Menu";

/** The zone the presets and a typed date are read in: this device's. */
const zone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;

/** 9:00 on the day `days` after `from`, local time. */
function nineOn(from: Date, days: number) {
  const at = new Date(from);
  at.setDate(at.getDate() + days);
  at.setHours(9, 0, 0, 0);
  return at;
}

/** The three one-click times, measured from `now`. */
export function snoozePresets(now: Date) {
  // Next Monday, a week ahead when today is Monday.
  const toMonday = (8 - now.getDay()) % 7 || 7;
  return [
    {
      id: "hour",
      label: "webInbox.snoozeHour",
      at: new Date(now.getTime() + 60 * 60_000),
    },
    { id: "tomorrow", label: "webInbox.snoozeTomorrow", at: nineOn(now, 1) },
    { id: "monday", label: "webInbox.snoozeMonday", at: nineOn(now, toMonday) },
  ] as const satisfies readonly { id: string; label: PlainKey; at: Date }[];
}

/**
 * A typed time ("Freitag 14 Uhr", "fri 2pm", "morgen"), read on the device
 * with no round trip. A day without a time means 9:00. Undefined while the
 * text names no day; `past` when it names one that is over.
 */
export function snoozeAt(
  text: string,
  language: Language,
  now = new Date(),
): Date | "past" | undefined {
  if (!text.trim() || text.length > 400) return undefined;
  const { match } = parseNaturalDate(text, {
    locale: language,
    tz: zone(),
    now,
  });
  if (!match?.date || match.kind !== "date") return undefined;
  const at = new Date(`${match.date}T${match.time ?? "09:00"}:00`);
  if (Number.isNaN(at.getTime())) return undefined;
  return at.getTime() <= now.getTime() ? "past" : at;
}

/** "Mo., 22. Dez., 09:00" in the reader's language. */
/**
 * The rows one snooze has to name. `inbox.clear` snoozes and wakes every
 * unread sibling of a row (same task or same request) in one transaction, so
 * a card of siblings is one call on its first row; only rows that share
 * nothing are named on their own.
 */
export function snoozeTargets<
  Row extends {
    id: string;
    taskId?: string | null;
    requestId?: string | null;
  },
>(rows: readonly Row[]): Row[] {
  const seen = new Set<string>();
  return rows.filter((row) => {
    const key = row.requestId
      ? `request:${row.requestId}`
      : row.taskId
        ? `task:${row.taskId}`
        : `row:${row.id}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export function snoozeLabel(language: Language, at: Date) {
  return formatDate(language, at, {
    weekday: "short",
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/**
 * When the card comes back: one click on a preset (or 1, 2, 3), or a time
 * typed in your own words; a letter starts typing. The page's keys rest
 * while it is open, so 1 to 4 never decide the card behind it.
 */
export function SnoozeMenu({
  open,
  onOpenChange,
  trigger,
  onPick,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  trigger: ReactElement;
  onPick: (at: Date) => void;
}) {
  const t = useT();
  const language = useLanguage();
  const [text, setText] = useState("");
  const first = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const hint = useId();
  useScope("modal", open);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the times are fresh each time it opens
  const presets = useMemo(() => snoozePresets(new Date()), [open]);
  const typed = useMemo(() => snoozeAt(text, language), [text, language]);

  useEffect(() => {
    if (!open) return;
    setText("");
    const frame = requestAnimationFrame(() =>
      first.current?.focus({ preventScroll: true }),
    );
    return () => cancelAnimationFrame(frame);
  }, [open]);

  const pick = (at: Date) => {
    onOpenChange(false);
    onPick(at);
  };

  // 1 to 3 pick a time; the card's own options rest while this is open.
  useShortcut(
    "inbox.option",
    (event) => {
      const preset = presets[Number(event.key) - 1];
      if (!preset) return pass;
      pick(preset.at);
    },
    { scope: "modal", enabled: open, keys: ["1", "2", "3"] },
  );

  // A letter goes to the field: typing is how a date is written.
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target === field.current) return;
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key.length === 1 && event.key !== " ")
      field.current?.focus({ preventScroll: true });
  };

  return (
    <Popover
      open={open}
      onOpenChange={onOpenChange}
      side="top"
      align="center"
      className="w-[min(288px,calc(100vw-32px))] p-1.5"
      trigger={trigger}
    >
      {/* biome-ignore lint/a11y/noStaticElementInteractions: keys of the buttons inside */}
      <div onKeyDown={onKeyDown}>
        <div className="px-2.5 pt-1.5 pb-1 text-eyebrow font-semibold text-text-3">
          {t("webInbox.snoozeTitle")}
        </div>
        {presets.map((preset, index) => (
          <button
            key={preset.id}
            ref={index === 0 ? first : undefined}
            type="button"
            onClick={() => pick(preset.at)}
            className={cx(
              menuItem,
              "w-full text-text hover-fine:bg-fill-2 focus-visible:bg-fill-3",
            )}
          >
            <span className="flex-1 truncate text-left">{t(preset.label)}</span>
            <span className="tabular text-[12.5px] font-normal text-text-3">
              {preset.id === "hour"
                ? formatDate(language, preset.at, {
                    hour: "2-digit",
                    minute: "2-digit",
                  })
                : formatDate(language, preset.at, {
                    weekday: "short",
                    day: "numeric",
                    month: "short",
                  })}
            </span>
            <Kbd keys={[String(index + 1)]} className="ml-1" />
          </button>
        ))}
        <form
          className="mx-1 mt-1.5 mb-0.5 border-t border-line pt-1.5"
          onSubmit={(event) => {
            event.preventDefault();
            if (typed instanceof Date) pick(typed);
          }}
        >
          <input
            ref={field}
            value={text}
            data-own-size
            enterKeyHint="done"
            autoComplete="off"
            aria-label={t("webInbox.snoozeTyped")}
            aria-invalid={typed === "past" ? true : undefined}
            aria-describedby={hint}
            placeholder={t("webInbox.snoozePlaceholder")}
            onChange={(event) => setText(event.target.value)}
            className="well h-9 w-full rounded-[10px] px-2.5 text-meta text-text outline-none placeholder:text-text-3 focus:shadow-[inset_0_0_0_1.5px_var(--color-strom)] pointer-coarse:h-11 pointer-coarse:text-[16px]"
          />
          <p
            id={hint}
            aria-live="polite"
            className={cx(
              "tabular min-h-6 px-1 pt-1 text-[12.5px]",
              typed === "past" ? "text-glut-ink" : "text-text-2",
              !text.trim() && "invisible",
            )}
          >
            {typed instanceof Date
              ? snoozeLabel(language, typed)
              : typed === "past"
                ? t("webInbox.snoozePast")
                : t("webInbox.snoozeUnknown")}
          </p>
        </form>
      </div>
    </Popover>
  );
}
