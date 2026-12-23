import { Link, useLocation } from "@tanstack/react-router";
import { useT } from "../i18n";
import { useView } from "../settings/view";
import { toggleViewPanel } from "../settings/view-panel";
import { ShellTimer, useTimer } from "../time/Timer";
import { CountBadge, countOnIcon } from "../ui/CountBadge";
import { cx } from "../ui/cx";
import { IconInbox, IconPlus, IconSearch, IconView } from "../ui/icons";
import { Tooltip } from "../ui/Tooltip";
import { Wordmark } from "../ui/Wordmark";
import { usePlaceVisible } from "./areas";
import { useInboxCount } from "./data";
import { activeTab, navTabs } from "./nav";
import { useNewTask } from "./new-task";
import { Places } from "./Places";
import { useShell } from "./shell-state";

export const barButton =
  "press relative flex size-9 shrink-0 items-center justify-center rounded-[12px] text-text-2 outline-none transition-[background-color,color] duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid data-[popup-open]:bg-fill-2 data-[popup-open]:text-text pointer-coarse:size-11";

/**
 * The bar: the wordmark, the four places in one capsule of glass, and at its
 * end what you reach for from anywhere (the timer, a new task, search, how it
 * all looks, and one menu with every other place). On a phone the places take a row of
 * their own.
 */
export function TopBar() {
  const t = useT();
  const { setPaletteOpen } = useShell();
  const newTask = useNewTask();
  const { pile } = useView();
  const waiting = useInboxCount();
  // Below a laptop's width the bar is short. A running timer or the Inbox
  // takes the place of "new task" (the list's first line does the same), and
  // the wordmark is down to its Z where the places stand beside it.
  const running = !!useTimer()?.entry;
  const more = Number(!pile) + Number(running);
  return (
    <header className="relative z-30 flex h-[60px] shrink-0 items-center gap-[18px] pr-[18px] pl-[22px] max-md:h-auto max-md:flex-wrap max-md:gap-x-1 max-md:gap-y-0 max-md:px-2 max-md:pt-[calc(var(--safe-top)+4px)] max-md:pb-1.5 max-md:pl-4">
      <Link
        to="/"
        aria-label={t("shell.homeLabel")}
        className="rounded-[6px] outline-none focus-visible:outline-solid"
      >
        <Wordmark
          height={24}
          className={cx(
            more > 0 && "max-[379px]:hidden md:max-lg:hidden",
            more > 1 && "max-md:hidden",
          )}
        />
        <Wordmark
          mark
          height={24}
          className={cx(
            "hidden",
            more > 0 && "max-[379px]:block md:max-lg:block",
            more > 1 && "max-md:block",
          )}
        />
      </Link>
      <Tabs />
      <div className="ml-auto flex min-w-0 items-center gap-0.5">
        <ShellTimer />
        <Tooltip content={t("shell.newTask")} shortcut="newTask">
          <button
            type="button"
            data-sound="press"
            onClick={newTask}
            aria-label={t("shell.newTask")}
            className={cx(
              barButton,
              "max-[359px]:hidden",
              more > 0 && "max-md:hidden",
              running && "md:max-lg:hidden",
            )}
          >
            <IconPlus size={19} strokeWidth={1.7} />
          </button>
        </Tooltip>
        <Tooltip content={t("shell.search")} shortcut="palette">
          <button
            type="button"
            onClick={() => setPaletteOpen(true)}
            aria-label={t("shell.searchAndCommands")}
            className={barButton}
          >
            <IconSearch size={18} />
          </button>
        </Tooltip>
        {/* Without the pile beside the tasks, the bar says how many wait. */}
        {!pile && (
          <Tooltip content={t("nav.inbox")} shortcut="nav.inbox">
            <Link
              to="/inbox"
              aria-label={`${t("nav.inbox")}: ${t("desks.yours", { count: waiting })}`}
              className={barButton}
            >
              <IconInbox size={18} />
              <CountBadge
                count={waiting}
                unit="shell.open"
                className={cx(countOnIcon, "max-md:top-0.5 max-md:right-0.5")}
              />
            </Link>
          </Tooltip>
        )}
        <Tooltip content={t("view.title")} shortcut="view">
          <button
            type="button"
            data-view-button
            onClick={toggleViewPanel}
            aria-label={t("view.title")}
            className={cx(barButton, more > 1 && "max-[339px]:hidden")}
          >
            <IconView size={18} />
          </button>
        </Tooltip>
        <Places />
      </div>
    </header>
  );
}

/** The four places; the one you are in is a raised lens of metal. */
function Tabs() {
  const t = useT();
  const path = useLocation({ select: (location) => location.pathname });
  const active = activeTab(path);
  const visible = usePlaceVisible();
  const { slim } = useView();
  return (
    <nav
      aria-label={t("shell.mainNavigation")}
      data-lens="clear"
      className="glass-dense flex h-10 shrink-0 rounded-[20px] p-1 max-md:order-last max-md:mt-0.5 max-md:-ml-2 max-md:h-[46px] max-md:w-[calc(100%+8px)] max-md:rounded-[23px]"
    >
      {navTabs
        .filter((item) => visible(item.to))
        .map((item) => (
          <Tooltip
            key={item.to}
            content={item.hint && !slim ? t(item.hint) : t(item.label)}
            shortcut={item.shortcut}
          >
            <Link
              to={item.to}
              // Wherever you are in a place, its tab leads back to its start.
              search={{}}
              aria-current={active === item.to ? "page" : undefined}
              className={cx(
                "flex h-8 items-center justify-center rounded-[16px] px-3.5 text-[14.5px] font-medium whitespace-nowrap text-text-2 outline-none transition-[color] duration-150 hover-fine:text-text focus-visible:outline-solid max-md:h-[38px] max-md:flex-1 max-md:rounded-[19px] max-md:px-0 max-md:text-[15px]",
                "aria-[current=page]:scale-y-[1.06] aria-[current=page]:text-text aria-[current=page]:[background-image:linear-gradient(180deg,var(--key-top),var(--key-bottom))] aria-[current=page]:shadow-[inset_0_1px_0_var(--key-specular),inset_0_0_0_1px_rgb(128_132_140/0.16),0_3px_9px_-3px_rgb(0_0_0/0.55)]",
              )}
            >
              {slim && <item.icon size={18} />}
              <span className={cx(slim && "sr-only")}>{t(item.label)}</span>
            </Link>
          </Tooltip>
        ))}
    </nav>
  );
}
