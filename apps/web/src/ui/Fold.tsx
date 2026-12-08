import type { ReactNode } from "react";
import { cx } from "./cx";
import { IconChevron } from "./icons";

/**
 * A quiet "show more": a line with a chevron that opens what is behind it.
 * For what a person needs sometimes, not every time. The summary line is at
 * least 44 px tall on touch and keyboard focusable like any `<details>`.
 */
export function Fold({
  summary,
  children,
  className,
  open,
}: {
  summary: ReactNode;
  children: ReactNode;
  className?: string;
  open?: boolean;
}) {
  return (
    <details open={open} className={cx("group", className)}>
      <summary className="-mx-2 flex min-h-9 w-fit cursor-pointer list-none items-center gap-1.5 rounded-full px-2 text-meta text-text-2 outline-none select-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-11 [&::-webkit-details-marker]:hidden">
        <IconChevron
          size={12}
          className="transition-transform duration-150 ease-[var(--ease-out)] group-open:rotate-90"
        />
        {summary}
      </summary>
      <div className="pt-1">{children}</div>
    </details>
  );
}
