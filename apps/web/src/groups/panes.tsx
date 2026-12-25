import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconChevron } from "../ui/icons";

/**
 * A list and what is chosen in it, side by side where the screen of the groups
 * is wide enough, else one after the other.
 */
export const twoPanes =
  "grid min-w-0 gap-6 @2xl:grid-cols-[200px_minmax(0,1fr)] @2xl:gap-7 @4xl:grid-cols-[250px_minmax(0,1fr)]";

export function BackToList({
  onClick,
  children,
}: {
  onClick: () => void;
  children: string;
}) {
  return (
    <Button
      variant="ghost"
      size="sm"
      icon={<IconChevron size={14} className="rotate-180" />}
      onClick={onClick}
      className="mb-3 -ml-3 @2xl:hidden"
    >
      {children}
    </Button>
  );
}

export function ListButton({
  current,
  title,
  detail,
  mark,
  onClick,
}: {
  current: boolean;
  title: string;
  detail: string;
  /** A short word after the title. */
  mark?: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-current={current || undefined}
      onClick={onClick}
      className={cx(
        "press flex min-h-13 w-full min-w-0 items-center justify-between gap-2 rounded-control px-3 py-1.5 text-left outline-none hover-fine:bg-fill-1 focus-visible:outline-solid",
        current && "@2xl:glass-lit",
      )}
    >
      <span className="min-w-0">
        <span className="block truncate text-body font-medium text-text">
          {title}
          {mark && (
            <span className="ml-1.5 text-meta font-normal text-text-2">
              {mark}
            </span>
          )}
        </span>
        <span className="block truncate text-meta text-text-2">{detail}</span>
      </span>
      <IconChevron size={14} className="shrink-0 text-text-2 @2xl:hidden" />
    </button>
  );
}

/**
 * The colour of a sheet without its transparency, for what stays in place while
 * text moves under it. A browser that cannot take it apart gets the sheet.
 */
export const solidSheet =
  "bg-sheet supports-[color:rgb(from_red_r_g_b)]:bg-[rgb(from_var(--color-sheet)_r_g_b)]";
