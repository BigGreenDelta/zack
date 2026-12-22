import { useLocation, useNavigate } from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";
import { WinCapture } from "../asse/Wins";
import { MessageLink } from "../chat/MessageLink";
import { QuickIdeaDialog } from "../ideas/QuickIdeaDialog";
import "../asse/asse.css";
import { useT } from "../i18n";
import { Pile } from "../inbox/Pile";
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
import { useShownLook } from "../settings/look";
import { SettingsDialog } from "../settings/SettingsDialog";
import { TranscriptDrop } from "../sources/TranscriptDrop";
import { useTaskActions } from "../tasks/actions";
import { Composer } from "../tasks/ComposerDialog";
import { QuickPicker } from "../tasks/pickers";
import { TaskPanel } from "../tasks/TaskPanelSheet";
import { Desks } from "../team/Desks";
import { TimeProvider } from "../time/Timer";
import { cx } from "../ui/cx";
import { useLens } from "../ui/lens";
import { useNarrow } from "../ui/media";
import { toast, undoVisibleToast } from "../ui/Toast";
import { useAreaOn, usePlaceVisible } from "./areas";
import { DropTray } from "./DropTray";
import { useInboxCount } from "./data";
import { FileDrops } from "./FileDrops";
import { useLastPlace } from "./last-place";
import { allNav, type NavItem, navId } from "./nav";
import { useNewTask } from "./new-task";
import { ShellProvider, useShell } from "./shell-state";
import { TopBar } from "./TopBar";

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
            <NavShortcut key={navId(item)} id={item.shortcut} item={item} />
          ) : null,
        )}
    </>
  );
}

function NavShortcut({ id, item }: { id: ShortcutId; item: NavItem }) {
  const navigate = useNavigate();
  useShortcut(
    id,
    () => void navigate({ to: item.to, search: item.search ?? {} }),
    { scope: ["app", "panel"] },
  );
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
 * The app frame: the bar, the glass pane the page lies in, what waits for
 * you beside the tasks, and the desks. Around it the global overlays
 * (palette, composer, help, task panel, pickers).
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
  // Subscribed here, so the page follows the device between day and night.
  useShownLook();
  useLens();
  useLastPlace();
  const ideas = useAreaOn("ideas");
  const asse = useAreaOn("asse");
  const path = useLocation({ select: (location) => location.pathname });
  const phone = useNarrow();
  // The pile lies beside the tasks, also beside a project's while something
  // waits. A page that needs its width (a project's timeline) keeps it.
  const projects = useLocation({
    select: ({ pathname, search }) =>
      /^\/projekte(\/[^/]+)?$/.test(pathname) && !("tab" in search),
  });
  const waiting = useInboxCount() > 0;
  // On a phone the pile comes first on the start and nowhere else: my day and
  // one person's tasks are what was asked for there.
  const narrowed = useLocation({
    select: ({ search }) => "heute" in search || "wer" in search,
  });
  const pile =
    path === "/inbox" ||
    (path === "/" && !(phone && narrowed)) ||
    (projects && waiting && !phone);
  // The room is its own floor of glass; every other page lies in one pane.
  const room = path === "/team";
  return (
    <ShellProvider>
      <TimeProvider>
        <GlobalShortcuts />
        <div className="flex h-dvh flex-col overflow-hidden">
          <TopBar />
          <div
            id="workspace"
            className={cx(
              "relative min-h-0 flex-1 md:grid md:grid-rows-[minmax(0,1fr)] md:gap-4 md:px-[18px] md:pb-1",
              "max-md:overflow-y-auto max-md:overscroll-contain max-md:px-2",
              // The desks float over the page on a phone; the room has its own.
              room
                ? "max-md:pb-[calc(var(--safe-bottom)+12px)]"
                : "max-md:fade-dock max-md:scroll-pb-[calc(var(--dock)+1rem)] max-md:pb-[calc(var(--dock)+1rem)]",
              pile
                ? "md:grid-cols-[minmax(0,1fr)_clamp(340px,33vw,476px)]"
                : "md:grid-cols-[minmax(0,1fr)]",
            )}
          >
            {pile && <Pile />}
            {/* The glass lies behind the page, not around it: a pane that
                filters its backdrop would hold every `fixed` child. */}
            <div
              className={cx(
                "relative min-w-0 md:order-first md:min-h-0",
                path === "/inbox" && "max-md:hidden",
              )}
            >
              {!room && (
                <div
                  aria-hidden="true"
                  data-lens={phone ? undefined : ""}
                  className="glass-pane absolute inset-0 rounded-window max-md:rounded-[22px] max-md:backdrop-filter-none"
                />
              )}
              <main
                id="main"
                data-file-drop="page"
                className={cx(
                  "relative md:h-full md:overflow-y-auto md:overscroll-contain",
                  !room &&
                    "rounded-window [scrollbar-gutter:stable] max-md:min-h-[60dvh]",
                )}
              >
                {children}
              </main>
            </div>
          </div>
          <Desks />
        </div>
        <DropTray />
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
        <MessageLink />
      </TimeProvider>
    </ShellProvider>
  );
}
