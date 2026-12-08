import type { ReactNode } from "react";
import { cx } from "./cx";

/** One quiet line where content would be, e.g. "Alles erledigt." */
export function EmptyState({
  children,
  action,
  className,
}: {
  children: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cx(
        "flex min-h-48 flex-col items-center justify-center gap-4 px-6 text-center text-[17px] leading-6 font-medium text-balance text-text-2",
        className,
      )}
    >
      <p>{children}</p>
      {action}
    </div>
  );
}
