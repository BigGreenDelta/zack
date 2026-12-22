import { Children, type ReactNode } from "react";

/** A link or button inside a `MetaLine`: plain text that answers; on touch its hit area is 44 px without moving the line. */
export const metaLink =
  "min-w-0 rounded-[4px] text-left underline-offset-4 outline-none transition-colors duration-150 hover-fine:text-text hover-fine:underline focus-visible:outline-solid pointer-coarse:-my-3 pointer-coarse:py-3";

/**
 * Short facts in one quiet line, with a middot between them. Each fact
 * carries its own dot in front, and the dot of whatever starts a line falls
 * outside the visible box: when the line wraps on a phone, no "·" is left
 * hanging at either end. Facts that are false, null or render nothing leave
 * no dot behind.
 */
export function MetaLine({ children }: { children: ReactNode }) {
  return (
    <span className="-ml-[17px] flex min-w-0 flex-wrap items-center gap-y-1 [clip-path:inset(-12px_-12px_-12px_12px)]">
      {Children.toArray(children).map((fact, index) => (
        <span
          // biome-ignore lint/suspicious/noArrayIndexKey: facts have no identity, only an order
          key={index}
          className="relative flex max-w-full min-w-0 items-center gap-1.5 pl-[17px] before:absolute before:left-[7px] before:text-text-3 before:content-['·'] empty:hidden"
        >
          {fact}
        </span>
      ))}
    </span>
  );
}
