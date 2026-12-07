import type { ReactNode } from "react";
import { cx } from "../ui/cx";

/**
 * Page title (28 px) with an optional quiet meta line and actions on the
 * right. Sits at the top of the centered 760 px column.
 */
export function PageHeader({
  title,
  meta,
  actions,
  className,
}: {
  title: ReactNode;
  meta?: ReactNode;
  actions?: ReactNode;
  className?: string;
}) {
  return (
    <header
      className={cx(
        "flex items-end gap-4 pt-10 pb-6 max-sm:pt-6 max-sm:pb-4",
        className,
      )}
    >
      <div className="min-w-0 flex-1">
        <h1 className="truncate text-page font-medium">{title}</h1>
        {meta && <p className="mt-1 text-meta text-text-2">{meta}</p>}
      </div>
      {actions && (
        <div className="flex shrink-0 items-center gap-2">{actions}</div>
      )}
    </header>
  );
}

/** The centered content column used by list pages. */
export function PageColumn({
  children,
  wide = false,
}: {
  children: ReactNode;
  wide?: boolean;
}) {
  return (
    <div
      className={cx(
        "mx-auto w-full px-4 pb-24 sm:px-8",
        wide ? "max-w-[1264px]" : "max-w-[824px]",
      )}
    >
      {children}
    </div>
  );
}

/** One-line page for destinations that are built next. */
export function PlaceholderPage({ title }: { title: string }) {
  return (
    <PageColumn>
      <PageHeader title={title} />
      <p className="text-body text-text-2">Diese Ansicht folgt in Kürze.</p>
    </PageColumn>
  );
}
