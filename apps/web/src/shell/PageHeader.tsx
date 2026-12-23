import type { ReactNode } from "react";
import { useT } from "../i18n";
import { cx } from "../ui/cx";

/**
 * Page title with an optional quiet meta line, an
 * `aside` at the right end of that line (the day blocks on Heute), actions
 * at the top right and an optional `tabs` row (`ui/PageTabs`) below. Sits at
 * the top of the page column; every destination uses it, so the title's
 * left edge and baseline never move.
 */
export function PageHeader({
  title,
  meta,
  aside,
  actions,
  tabs,
  className,
}: {
  title: ReactNode;
  meta?: ReactNode;
  aside?: ReactNode;
  actions?: ReactNode;
  tabs?: ReactNode;
  className?: string;
}) {
  return (
    <header
      className={cx(
        "glass:pt-[22px] glass:pb-4 glass:max-md:pt-5 classic:pt-[30px] classic:pb-5 classic:max-md:pt-6 classic:max-md:pb-4",
        className,
      )}
    >
      <div className="flex flex-wrap items-start gap-x-4 gap-y-2">
        <h1 className="text-lit min-w-0 flex-[1_1_auto] pb-1 hyphens-auto [overflow-wrap:anywhere] text-balance text-page font-semibold classic:max-md:text-[42px] classic:max-md:leading-[46px]">
          {title}
        </h1>
        {actions && (
          <div className="flex shrink-0 items-center gap-2 classic:pt-2 classic:max-md:pt-1.5">
            {actions}
          </div>
        )}
      </div>
      {(meta || aside) && (
        <div className="mt-0.5 flex flex-wrap items-center justify-between gap-x-6 gap-y-3 text-body text-text-2 classic:mt-1 classic:max-md:text-lede">
          {meta && <p className="min-w-0 text-pretty">{meta}</p>}
          {aside}
        </div>
      )}
      {tabs && <div className="mt-4 classic:md:mt-5">{tabs}</div>}
    </header>
  );
}

const columnSpace =
  "px-[22px] sm:px-8 glass:pb-16 glass:max-md:px-4 classic:pb-32";
const columnWidth = "mx-auto w-full max-w-[824px]";
/** The page column for an element that is more than that. */
export const pageColumn = `${columnSpace} ${columnWidth}`;

/**
 * The page column. Every destination starts at the same left edge: the one
 * of the centred 824 px column. A `wide` page (boards, tables, the team)
 * keeps that edge and grows to the right, up to 1264 px, so its title does
 * not jump when you switch pages.
 */
export function PageColumn({
  children,
  wide = false,
  className,
}: {
  children: ReactNode;
  wide?: boolean;
  className?: string;
}) {
  return (
    <div
      className={cx(
        columnSpace,
        wide
          ? "ml-[max(0px,calc((100%-824px)/2))] max-w-[1264px]"
          : columnWidth,
        className,
      )}
    >
      {children}
    </div>
  );
}

/** One-line page for destinations that are built next. */
export function PlaceholderPage({ title }: { title: string }) {
  const t = useT();
  return (
    <PageColumn>
      <PageHeader title={title} />
      <p className="text-body text-text-2">{t("shell.comingSoon")}</p>
    </PageColumn>
  );
}
