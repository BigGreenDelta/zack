import { useT } from "../i18n";
import { cx } from "../ui/cx";
import type { FieldChange } from "./describe";

/**
 * An expanded history entry: a quiet before → after block. One ink, no
 * colour: the old value is struck through and dimmer, the new one reads.
 */
export function ChangeDetail({
  change,
  className,
}: {
  change: FieldChange;
  className?: string;
}) {
  const t = useT();
  const text = cx(
    "min-w-0 break-words whitespace-pre-line",
    change.long && "line-clamp-4",
  );
  const label = "pt-px text-[12px] font-medium text-text-3";
  return (
    <div
      className={cx(
        "grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1.5 rounded-[8px] bg-fill-1 px-3 py-2.5 text-meta shadow-[inset_0_0_0_1px_var(--color-line)]",
        className,
      )}
    >
      <span className={label}>{t("webHistory.beforePrefix")}</span>
      <del className={cx(text, "text-text-2 decoration-text-3")}>
        {change.before}
      </del>
      <span className={label}>{t("webHistory.afterPrefix")}</span>
      <ins className={cx(text, "text-text no-underline")}>{change.after}</ins>
    </div>
  );
}
