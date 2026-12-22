import type { ReactNode } from "react";
import { cx } from "./cx";

/** A control in a toolbar: the same height as a segmented switch or a select. */
export const barChip =
  "press inline-flex h-bar shrink-0 items-center gap-1.5 rounded-full px-3.5 text-meta font-medium whitespace-nowrap max-sm:gap-1 max-sm:px-3 outline-none transition-[background-color,box-shadow,color,transform] duration-150 focus-visible:outline-solid";
export const barChipIdle =
  "bg-fill-1 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:bg-fill-2 hover-fine:text-text data-[popup-open]:bg-fill-2 data-[popup-open]:text-text";
/** A filter that is on. */
export const barChipOn =
  "bg-strom/20 text-text shadow-[inset_0_0_0_1px_color-mix(in_oklab,var(--color-strom)_55%,transparent)]";

/**
 * The one row of controls above a list. Everything in it is `h-bar` high and
 * starts at the page's edge. It never becomes two rows: on a phone it scrolls
 * sideways up to the screen's edge.
 */
export function Toolbar({
  children,
  className,
}: {
  children: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cx(
        "no-scrollbar flex items-center gap-2 py-0.5 max-sm:-mx-[22px] max-sm:overflow-x-auto max-sm:px-[22px]",
        className,
      )}
    >
      {children}
    </div>
  );
}
