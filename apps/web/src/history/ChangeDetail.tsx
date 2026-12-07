import { cx } from "../ui/cx";
import type { FieldChange } from "./describe";

/** An expanded history entry: the old value struck through, the new below. */
export function ChangeDetail({
  change,
  className,
}: {
  change: FieldChange;
  className?: string;
}) {
  const text = cx(
    "break-words whitespace-pre-line",
    change.long && "line-clamp-4",
  );
  return (
    <div className={cx("flex flex-col gap-1 text-meta", className)}>
      <del className={cx(text, "text-text-3")}>
        <span className="sr-only">Vorher: </span>
        {change.before}
      </del>
      <ins className={cx(text, "text-text-2 no-underline")}>
        <span className="sr-only">Nachher: </span>
        {change.after}
      </ins>
    </div>
  );
}
