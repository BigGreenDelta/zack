import { Link, useLocation, useNavigate } from "@tanstack/react-router";
import { type ReactNode, useEffect, useState } from "react";
import { WinCapture } from "../asse/Wins";
import { ChatDrawer } from "../chat/ChatDrawer";
import { openChat, useChatUnread } from "../chat/relay";
import { QuickIdeaDialog } from "../ideas/QuickIdeaDialog";
import "../asse/asse.css";
import { useT } from "../i18n";
import { HelpOverlay } from "../keyboard/HelpOverlay";
import { CommandPalette } from "../keyboard/PaletteDialog";
import { useActiveScope, useShortcut } from "../keyboard/registry";
import {
  type AlleView,
  alleViews,
  bindTaskCopy,
  type ShortcutId,
} from "../keyboard/shortcuts";
import { useLiveInvalidation } from "../lib/api";
import { fetchParts } from "../lib/part";
import { undoWhileSaving } from "../projects/placement";
import { SettingsDialog } from "../settings/SettingsDialog";
import { TranscriptDrop } from "../sources/TranscriptDrop";
import { useTaskActions } from "../tasks/actions";
import { Composer } from "../tasks/ComposerDialog";
import { QuickPicker } from "../tasks/pickers";
import { TaskPanel } from "../tasks/TaskPanelSheet";
import { ShellTimer, TimeProvider } from "../time/Timer";
import { Orb } from "../ui/Button";
import { CountBadge, countInRow, countOnTab } from "../ui/CountBadge";
import { BottomSheet } from "../ui/Dialog";
import {
  IconAll,
  IconComment,
  IconInbox,
  IconMore,
  IconPlus,
  IconToday,
} from "../ui/icons";
import { toast, undoVisibleToast } from "../ui/Toast";
import { useAreaOn, usePlaceVisible } from "./areas";
import { useInboxCount } from "./data";
import { FileDrops } from "./FileDrops";
import { allNav, type NavItem } from "./nav";
import { useNewTask } from "./new-task";
import { Rail, toggleRail } from "./Rail";
import { ShellProvider, useShell } from "./shell-state";

function PortfolioCapture() {
  const { winCaptureOpen, setWinCaptureOpen } = useShell();
  return (
    <WinCapture open={winCaptureOpen} close={() => setWinCaptureOpen(false)} />
  );
}

function GlobalShortcuts() {
  const shell = useShell();
  const actions = useTaskActions();
  const newTask = useNewTask();
  const scope = useActiveScope();
  const t = useT();
  const selected = shell.selected;
  useEffect(() => {
    if (!selected || scope !== "app") return;
    return bindTaskCopy(selected, () => toast(t("webWiki.kopiert")));
  }, [scope, selected, t]);
  const visible = usePlaceVisible();
  const both = { scope: "app" } as const;
  useShortcut("palette", () => shell.setPaletteOpen(!shell.paletteOpen), {
    scope: "*",
  });
  useShortcut("search", () => shell.setPaletteOpen(true), both);
  useShortcut("newTask", () => newTask({ instant: true }), both);
  useShortcut("help", () => shell.setHelpOpen(true), both);
  useShortcut("rail", toggleRail, both);
  useShortcut(
    "undo",
    () => {
      // A project move still being written is undone once it is saved.
      if (undoWhileSaving()) return;
      if (!undoVisibleToast()) actions.undo();
    },
    { scope: ["app", "panel"] },
  );
  return (
    <>
      {alleViews.map((view) => (
        <AlleShortcut key={view} view={view} />
      ))}
      {allNav
        .filter((item) => visible(item.to))
        .map((item) =>
          item.shortcut ? (
            <NavShortcut key={item.to} id={item.shortcut} to={item.to} />
          ) : null,
        )}
    </>
  );
}

function NavShortcut({ id, to }: { id: ShortcutId; to: NavItem["to"] }) {
  const navigate = useNavigate();
  useShortcut(id, () => void navigate({ to }), { scope: ["app", "panel"] });
  return null;
}

function AlleShortcut({ view }: { view: AlleView }) {
  const navigate = useNavigate();
  useShortcut(
    `alle.${view}`,
    () =>
      void navigate({
        to: "/alle",
        search: (previous) => ({ ...previous, ansicht: view }),
        resetScroll: false,
      }),
    { scope: ["app", "panel"] },
  );
  return null;
}

const tabs = [
  { to: "/", label: "nav.today", icon: IconToday },
  { to: "/inbox", label: "nav.inbox", icon: IconInbox },
  { to: "/alle", label: "nav.tasks", icon: IconAll },
] as const;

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
  const chat = useChatUnread();
  const path = useLocation({ select: (location) => location.pathname });
  const found = tabs.findIndex((tab) => tab.to === path);
  const active = more || found < 0 ? 3 : found;
  return (
    <nav
      aria-label={t("shell.navigation")}
      className="fixed inset-x-3.5 bottom-[var(--dock-bottom)] z-20 flex items-center gap-2.5 md:hidden"
    >
      <div className="glass-float dock-pane relative grid h-16 flex-1 grid-cols-4 rounded-full p-[5px]">
        <span
          aria-hidden="true"
          className="glass-lit absolute top-[5px] bottom-[5px] left-[5px] w-[calc((100%-10px)/4)] rounded-full transition-transform duration-[280ms] ease-[var(--ease-out)] motion-reduce:transition-none"
          style={{ transform: `translateX(${active * 100}%)` }}
        />
        {tabs.map((tab) => (
          <Link
            key={tab.to}
            to={tab.to}
            activeOptions={{ exact: true }}
            aria-current={!more && tab.to === path ? "page" : undefined}
            className={tabItem}
          >
            <tab.icon size={22} />
            {t(tab.label)}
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
          {t("shell.more")}
          {/* The chat is the first row behind it. */}
          <CountBadge count={chat} className={countOnTab} />
        </button>
      </div>
      <Orb
        size="xl"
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
  const chat = useChatUnread();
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
        {/* The chat lives here on a phone, so nothing floats over the rows. */}
        <button
          type="button"
          onClick={() => {
            onOpenChange(false);
            openChat();
          }}
          className="press mx-3 mt-1 mb-2 flex min-h-12 w-[calc(100%-24px)] items-center gap-3 rounded-[14px] bg-fill-1 px-3.5 text-body font-semibold text-text outline-none shadow-[inset_0_0_0_1px_var(--color-line)] transition-colors duration-150 active:bg-fill-2 focus-visible:outline-solid"
        >
          <IconComment size={20} className="text-text-2" />
          <span className="flex-1 text-left">{t("webShell.chat")}</span>
          <CountBadge count={chat} className={countInRow} />
        </button>
        <Rail inDrawer onTimer={() => onOpenChange(false)} />
      </div>
    </BottomSheet>
  );
}

/** Tells CSS how much of the bottom the on-screen keyboard covers. */
function useKeyboardInset() {
  useEffect(() => {
    const viewport = window.visualViewport;
    if (!viewport) return;
    const update = () => {
      const inset = Math.max(
        0,
        window.innerHeight - viewport.height - viewport.offsetTop,
      );
      document.documentElement.style.setProperty(
        "--keyboard",
        `${Math.round(inset)}px`,
      );
    };
    update();
    viewport.addEventListener("resize", update);
    viewport.addEventListener("scroll", update);
    return () => {
      viewport.removeEventListener("resize", update);
      viewport.removeEventListener("scroll", update);
    };
  }, []);
}

/**
 * The app frame: rail (or the dock on phones), the scrolling main column,
 * and the global overlays (palette, composer, help, task panel, pickers).
 */
export function AppShell({ children }: { children: ReactNode }) {
  useLiveInvalidation();
  useKeyboardInset();
  useEffect(fetchParts, []);
  // Browsers can restart click counting when navigation replaces the target.
  useEffect(() => {
    let source: { path: string; time: number; x: number; y: number } | null =
      null;
    const capture = (event: MouseEvent) => {
      const target = event.target;
      if (
        !(target instanceof Element) ||
        !event.detail ||
        event.button !== 0 ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        event.shiftKey
      )
        return;
      const previous = source;
      source = null;
      if (
        previous &&
        previous.path !== location.pathname &&
        target.closest("[data-task]") &&
        event.timeStamp - previous.time <= 500 &&
        Math.hypot(event.clientX - previous.x, event.clientY - previous.y) <= 5
      ) {
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      if (target.closest("a[href]"))
        source = {
          path: location.pathname,
          time: event.timeStamp,
          x: event.clientX,
          y: event.clientY,
        };
    };
    document.addEventListener("click", capture, true);
    return () => document.removeEventListener("click", capture, true);
  }, []);
  const [more, setMore] = useState(false);
  const ideas = useAreaOn("ideas");
  const asse = useAreaOn("asse");
  return (
    <ShellProvider>
      <TimeProvider>
        <GlobalShortcuts />
        {/* Two panes of glass: the rail is the clear one, the work surface is
          smoked so text holds its contrast. On a phone the page lies directly
          on the (darkened) backdrop. */}
        <div className="flex h-dvh overflow-hidden">
          <aside className="glass-clear hidden shrink-0 md:block">
            <Rail />
          </aside>
          <main
            id="main"
            data-file-drop="page"
            className="md:glass-smoke max-md:fade-dock relative min-w-0 flex-1 overflow-y-auto overscroll-contain [scrollbar-gutter:stable] max-md:pt-[var(--safe-top)] max-md:pb-[calc(var(--dock)+4rem)] md:shadow-[inset_1px_0_0_var(--color-line),var(--pane-depth)]"
          >
            {children}
          </main>
        </div>
        <div
          aria-hidden="true"
          className="dock-scrim pointer-events-none fixed inset-x-0 bottom-0 z-10 h-[calc(var(--dock)+28px)] md:hidden"
        />
        <ShellTimer mobile />
        <Dock onMore={() => setMore(true)} more={more} />
        <MoreSheet open={more} onOpenChange={setMore} />
        <TaskPanel />
        <Composer />
        {ideas && <QuickIdeaDialog />}
        <CommandPalette />
        {asse && <PortfolioCapture />}
        <HelpOverlay />
        <QuickPicker />
        <TranscriptDrop />
        <FileDrops />
        <SettingsDialog />
        <ChatDrawer />
      </TimeProvider>
    </ShellProvider>
  );
}
