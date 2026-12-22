import { useT } from "../i18n";
import { cx } from "./cx";

/** How much waits here: flat chrome, the same for the Inbox and the chat. */
export function CountBadge({
  count,
  unit = "shell.unread",
  className,
}: {
  count: number;
  /** What is counted, for screen readers. */
  unit?: "shell.unread" | "shell.open";
  className?: string;
}) {
  const t = useT();
  if (count <= 0) return null;
  return (
    <span
      className={cx(
        "chrome-face tabular flex shrink-0 items-center justify-center rounded-full leading-none font-bold",
        className,
      )}
    >
      {count}
      <span className="sr-only"> {t(unit)}</span>
    </span>
  );
}

/** In a row, after its name. */
export const countInRow = "h-5 min-w-[22px] px-1.5 text-[12px]";
/** On the corner of an icon; the icon's button is `relative`. */
export const countOnIcon =
  "absolute -top-0.5 -right-0.5 h-4 min-w-4 px-1 text-[10px]";
/** On the corner of a dock tab. */
export const countOnTab =
  "absolute top-1 left-[calc(50%+7px)] h-[18px] min-w-[18px] px-[5px] text-[11px]";
