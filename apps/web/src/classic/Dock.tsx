import { Link, useLocation } from "@tanstack/react-router";
import { useState } from "react";
import { useT } from "../i18n";
import { useView } from "../settings/view";
import { openViewPanel } from "../settings/view-panel";
import { useInboxCount } from "../shell/data";
import type { NavItem } from "../shell/nav";
import { useNewTask } from "../shell/new-task";
import { useDayShown, useNavTarget } from "../shell/start";
import { taskPageNumber } from "../tasks/task-link";
import { Orb } from "../ui/Button";
import { CountBadge, countOnTab } from "../ui/CountBadge";
import { cx } from "../ui/cx";
import { BottomSheet } from "../ui/Dialog";
import {
  IconAll,
  IconInbox,
  IconMore,
  IconPlus,
  IconToday,
  IconView,
} from "../ui/icons";
import { Rail } from "./Rail";
import { RailTimer } from "./RailTimer";

const tabs: Pick<NavItem, "to" | "search" | "label" | "icon">[] = [
  { to: "/", search: { heute: true }, label: "nav.today", icon: IconToday },
  { to: "/inbox", label: "nav.inbox", icon: IconInbox },
  { to: "/alle", label: "nav.tasks", icon: IconAll },
];

const tabItem =
  "relative z-10 flex flex-col items-center justify-center gap-[3px] rounded-full text-[11px] leading-none font-semibold text-contrast/85 outline-none transition-[color,transform] duration-150 ease-out active:scale-[0.94] focus-visible:outline-solid aria-[current=page]:text-contrast";

/**
 * The phone dock: a lens of glass under the thumb with the three places you
 * live in, "Mehr" for the rest, and the chrome orb for a new task.
 */
function Dock({ onMore, more }: { onMore: () => void; more: boolean }) {
  const t = useT();
  const newTask = useNewTask();
  const inbox = useInboxCount();
  const { slim } = useView();
  const target = useNavTarget();
  const day = useDayShown();
  const pathname = useLocation({ select: (location) => location.pathname });
  // `/` can open with everybody's tasks instead of my day.
  const path =
    (pathname === "/" && !day) || taskPageNumber(pathname) ? "/alle" : pathname;
  const found = tabs.findIndex((tab) => tab.to === path);
  const active = more || found < 0 ? 3 : found;
  return (
    <nav
      aria-label={t("shell.navigation")}
      className="fixed inset-x-3.5 bottom-[var(--dock-bottom)] z-20 flex items-center gap-2.5 md:hidden"
    >
      <div
        className={cx(
          "glass-float dock-pane relative grid flex-1 grid-cols-4 rounded-full p-[5px]",
          slim ? "h-[52px]" : "h-16",
        )}
      >
        <span
          aria-hidden="true"
          className="glass-lit absolute top-[5px] bottom-[5px] left-[5px] w-[calc((100%-10px)/4)] rounded-full transition-transform duration-[280ms] ease-[var(--ease-out)] motion-reduce:transition-none"
          style={{ transform: `translateX(${active * 100}%)` }}
        />
        {tabs.map((tab) => (
          <Link
            key={tab.to}
            {...target(tab)}
            activeOptions={{ exact: true }}
            aria-current={!more && tab.to === path ? "page" : undefined}
            className={tabItem}
          >
            <tab.icon size={22} />
            <span className={cx(slim && "sr-only")}>{t(tab.label)}</span>
            {tab.to === "/inbox" && (
              <CountBadge
                count={inbox}
                unit="shell.open"
                className={countOnTab}
              />
            )}
          </Link>
        ))}
        <button
          type="button"
          onClick={onMore}
          aria-current={active === 3 ? "page" : undefined}
          className={tabItem}
        >
          <IconMore size={22} />
          <span className={cx(slim && "sr-only")}>{t("shell.more")}</span>
        </button>
      </div>
      <Orb
        size={slim ? "dock" : "xl"}
        data-sound="press"
        onClick={newTask}
        aria-label={t("shell.newTask")}
      >
        <IconPlus size={26} strokeWidth={1.7} />
      </Orb>
    </nav>
  );
}

/** On a phone everything beyond the three tabs lives in a sheet. */
function MoreSheet({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const t = useT();
  return (
    <BottomSheet
      open={open}
      onOpenChange={onOpenChange}
      title={t("shell.navigation")}
    >
      {/* Navigating closes the sheet. */}
      {/* biome-ignore lint/a11y/noStaticElementInteractions: delegates link clicks, links stay focusable */}
      {/* biome-ignore lint/a11y/useKeyWithClickEvents: keyboard activation of links fires click too */}
      <div
        className="min-h-0 flex-1 overflow-y-auto overscroll-contain"
        onClick={(event) => {
          if ((event.target as HTMLElement).closest("a")) onOpenChange(false);
        }}
      >
        <button
          type="button"
          onClick={() => {
            onOpenChange(false);
            openViewPanel();
          }}
          className="press mx-3 mt-1 mb-2 flex min-h-12 w-[calc(100%-24px)] items-center gap-3 rounded-[14px] bg-fill-1 px-3.5 text-body font-semibold text-text shadow-[inset_0_0_0_1px_var(--color-line)] outline-none transition-colors duration-150 active:bg-fill-2 focus-visible:outline-solid"
        >
          <IconView size={20} className="text-text-2" />
          <span className="flex-1 text-left">{t("view.title")}</span>
        </button>
        <Rail inDrawer onTimer={() => onOpenChange(false)} />
      </div>
    </BottomSheet>
  );
}

/** Everything Classic has under the thumb: the dock, what lies behind "Mehr", a running timer. */
export function PhoneDock() {
  const [more, setMore] = useState(false);
  return (
    <>
      <div
        aria-hidden="true"
        className="dock-scrim pointer-events-none fixed inset-x-0 bottom-0 z-10 h-[calc(var(--dock)+28px)] md:hidden"
      />
      <RailTimer mobile />
      <Dock onMore={() => setMore(true)} more={more} />
      <MoreSheet open={more} onOpenChange={setMore} />
    </>
  );
}
