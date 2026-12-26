import { useLocation, useNavigate, useSearch } from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";
import { WinCapture } from "../asse/Wins";
import { MessageLink } from "../chat/MessageLink";
import { PhoneDock } from "../classic/Dock";
import { Rail } from "../classic/Rail";
import { QuickIdeaDialog } from "../ideas/QuickIdeaDialog";
import "../asse/asse.css";
import { OpenProjects } from "../groups/OpenProjects";
import { ShareProject } from "../groups/ShareProject";
import { useT } from "../i18n";
import { Pile, usePileShown } from "../inbox/Pile";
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
import { ViewPanel } from "../settings/ViewPanel";
import { changeView, useView } from "../settings/view";
import { toggleViewPanel } from "../settings/view-panel";
import { TranscriptDrop } from "../sources/TranscriptDrop";
import { useTaskActions } from "../tasks/actions";
import { Composer } from "../tasks/ComposerDialog";
import { QuickPicker } from "../tasks/pickers";
import { TaskPanel } from "../tasks/TaskPanelSheet";
import { taskPageNumber } from "../tasks/task-link";
import { Desks } from "../team/Desks";
import { TimeProvider } from "../time/Timer";
import { cx } from "../ui/cx";
import { useLens } from "../ui/lens";
import { useNarrow } from "../ui/media";
import { toast, undoVisibleToast } from "../ui/Toast";
import { MoveQuestion } from "../wiki/MoveQuestion";
import { useAreaOn, usePlaceVisible } from "./areas";
import { DropTray } from "./DropTray";
import { FileDrops } from "./FileDrops";
import { useLastPlace } from "./last-place";
import { allNav, type NavItem, navId } from "./nav";
import { useNewTask } from "./new-task";
import { ShellProvider, useShell } from "./shell-state";
import { useNavTarget } from "./start";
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
  const page = useLocation({ select: (loc) => taskPageNumber(loc.pathname) });
  const { t: panel } = useSearch({ strict: false });
  const both = { scope: page && !panel ? "panel" : "app" } as const;
  useShortcut("palette", () => shell.setPaletteOpen(!shell.paletteOpen), {
    scope: "*",
  });
  useShortcut("search", () => shell.setPaletteOpen(true), both);
  useShortcut("newTask", () => newTask({ instant: true }), both);
  useShortcut("help", () => shell.setHelpOpen(true), both);
  const { slim } = useView();
  useShortcut("rail", () => changeView({ slim: !slim }), { scope: "app" });
  useShortcut("view", toggleViewPanel, { scope: ["app", "panel"] });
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
  const target = useNavTarget();
  useShortcut(id, () => void navigate(target(item)), {
    scope: ["app", "panel"],
  });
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
 * The app frame. New: the bar, the glass pane the page lies in, what waits
 * for you beside the tasks, and the desks. Classic: the rail and the page, on
 * a phone the dock. What a person switched on or off holds in both. Around it
 * the global overlays (palette, composer, help, task panel, pickers).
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
  useLastPlace();
  const view = useView();
  const classic = view.design === "classic";
  useLens(!classic && !view.plain);
  const ideas = useAreaOn("ideas");
  const asse = useAreaOn("asse");
  const path = useLocation({ select: (location) => location.pathname });
  const phone = useNarrow();
  const pile = usePileShown();
  // The room is its own floor of glass; every other page lies in one pane.
  const room = !classic && path === "/team";
  return (
    <ShellProvider>
      <TimeProvider>
        <GlobalShortcuts />
        {/* One skeleton for both designs: `main` stays the same element, so a
            page keeps its scroll, its drafts and what is open in it while the
            frame around it changes. */}
        <div
          className={cx("flex h-dvh overflow-hidden", !classic && "flex-col")}
        >
          {classic ? (
            <aside key="rail" className="glass-clear hidden shrink-0 md:block">
              <Rail />
            </aside>
          ) : (
            <TopBar key="bar" />
          )}
          <div
            key="floor"
            className={cx(
              "flex min-h-0 min-w-0 flex-1 flex-col",
              // One sheet of smoke under everything beside the rail.
              classic &&
                "md:glass-smoke md:shadow-[inset_1px_0_0_var(--color-line),var(--pane-depth)]",
            )}
          >
            <div
              id="workspace"
              className={cx(
                "relative min-h-0 flex-1 md:grid md:grid-rows-[minmax(0,1fr)]",
                "max-md:overflow-y-auto max-md:overscroll-contain",
                classic
                  ? !view.desks && "max-md:pt-[var(--safe-top)]"
                  : "max-md:px-2 md:gap-4 md:px-[18px] md:pb-1",
                // The desks float over the page on a phone; the room has its own.
                room
                  ? "max-md:pb-[calc(var(--safe-bottom)+12px)]"
                  : "max-md:fade-dock max-md:scroll-pb-[calc(var(--dock)+1rem)] max-md:pb-[calc(var(--dock)+1rem)]",
                pile
                  ? cx(
                      "md:grid-cols-[minmax(0,1fr)_clamp(340px,33vw,476px)]",
                      classic &&
                        "md:max-lg:grid-cols-[minmax(0,1fr)_minmax(0,300px)]",
                    )
                  : "md:grid-cols-[minmax(0,1fr)]",
              )}
            >
              {pile && <Pile key="pile" />}
              {/* The glass lies behind the page, not around it: a pane that
                  filters its backdrop would hold every `fixed` child. */}
              <div
                key="page"
                className={cx(
                  "relative min-w-0 md:order-first md:min-h-0",
                  !classic && path === "/inbox" && "max-md:hidden",
                )}
              >
                {!classic && !room && (
                  <div
                    key="glass"
                    aria-hidden="true"
                    data-lens={phone ? undefined : ""}
                    className="glass-pane absolute inset-0 rounded-window max-md:rounded-[22px] max-md:backdrop-filter-none"
                  />
                )}
                <main
                  key="main"
                  id="main"
                  data-file-drop="page"
                  className={cx(
                    "relative md:h-full md:overflow-y-auto md:overscroll-contain",
                    !room && "[scrollbar-gutter:stable]",
                    !classic && !room && "rounded-window max-md:min-h-[60dvh]",
                  )}
                >
                  {children}
                </main>
              </div>
            </div>
            {view.desks && <Desks key="desks" />}
          </div>
        </div>
        {classic ? <PhoneDock key="dock" /> : <DropTray key="tray" />}
        <ViewPanel />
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
        <ShareProject />
        <OpenProjects />
        <MoveQuestion />
        <MessageLink />
      </TimeProvider>
    </ShellProvider>
  );
}
