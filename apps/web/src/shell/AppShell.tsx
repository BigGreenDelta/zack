import { Drawer } from "@base-ui/react/drawer";
import { Link, useNavigate } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { CommandPalette } from "../keyboard/CommandPalette";
import { HelpOverlay } from "../keyboard/HelpOverlay";
import { useScope, useShortcut } from "../keyboard/registry";
import {
  type AlleView,
  alleViews,
  type ShortcutId,
} from "../keyboard/shortcuts";
import { useLiveInvalidation } from "../lib/api";
import { SettingsDialog } from "../settings/Settings";
import { TranscriptDrop } from "../sources/TranscriptDrop";
import { useTaskActions } from "../tasks/actions";
import { Composer } from "../tasks/Composer";
import { QuickPicker } from "../tasks/pickers";
import { TaskPanel } from "../tasks/TaskPanel";
import { cx } from "../ui/cx";
import {
  IconBacklog,
  IconInbox,
  IconMore,
  IconPlus,
  IconToday,
} from "../ui/icons";
import { MetalFill } from "../ui/Metal";
import { useInboxCount } from "./data";
import { allNav, type NavItem } from "./nav";
import { Rail, toggleRail } from "./Rail";
import { ShellProvider, useShell } from "./shell-state";

function GlobalShortcuts() {
  const shell = useShell();
  const actions = useTaskActions();
  const both = { scope: "app" } as const;
  useShortcut("palette", () => shell.setPaletteOpen(!shell.paletteOpen), {
    scope: "*",
  });
  useShortcut("search", () => shell.setPaletteOpen(true), both);
  useShortcut("newTask", () => shell.openComposer(), both);
  useShortcut("help", () => shell.setHelpOpen(true), both);
  useShortcut("rail", toggleRail, both);
  useShortcut("undo", actions.undo, { scope: ["app", "panel"] });
  return (
    <>
      {alleViews.map((view) => (
        <AlleShortcut key={view} view={view} />
      ))}
      {allNav.map((item) =>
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

const barItem =
  "press flex h-12 flex-1 flex-col items-center justify-center gap-0.5 text-[11px] text-text-3 outline-none data-[status=active]:text-text focus-visible:text-text";

function BottomBar({ onMore }: { onMore: () => void }) {
  const { openComposer } = useShell();
  const inbox = useInboxCount();
  return (
    <nav
      aria-label="Navigation"
      className="fixed inset-x-0 bottom-0 z-20 flex items-center border-t border-line bg-[rgb(9_11_15/0.86)] px-2 pb-[env(safe-area-inset-bottom)] backdrop-blur-xl md:hidden"
    >
      <Link to="/" activeOptions={{ exact: true }} className={barItem}>
        <IconToday size={20} />
        Heute
      </Link>
      <Link to="/inbox" className={cx(barItem, "relative")}>
        <IconInbox size={20} />
        Inbox
        {inbox > 0 && (
          <span className="tabular absolute top-1 left-1/2 ml-1.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-text px-1 text-[10px] font-medium text-bg">
            {inbox}
          </span>
        )}
      </Link>
      <div className="flex flex-1 justify-center">
        <button
          type="button"
          onClick={() => openComposer()}
          aria-label="Neue Aufgabe"
          className="press rounded-full outline-none focus-visible:ring-2 focus-visible:ring-chrome"
        >
          <MetalFill
            kind="chrome"
            className="flex size-11 items-center justify-center rounded-full text-[#0b0d11] shadow-[inset_0_1px_0_rgb(255_255_255/0.9),0_2px_8px_rgb(0_0_0/0.6)]"
          >
            <IconPlus size={20} strokeWidth={1.8} />
          </MetalFill>
        </button>
      </div>
      <Link to="/backlog" className={barItem}>
        <IconBacklog size={20} />
        Backlog
      </Link>
      <button type="button" onClick={onMore} className={barItem}>
        <IconMore size={20} />
        Mehr
      </button>
    </nav>
  );
}

function MoreDrawer({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  useScope("modal", open);
  return (
    <Drawer.Root open={open} onOpenChange={onOpenChange} swipeDirection="left">
      <Drawer.Portal>
        <Drawer.Backdrop className="fixed inset-0 z-40 bg-black/55 transition-opacity duration-300 data-[ending-style]:opacity-0 data-[starting-style]:opacity-0" />
        <Drawer.Viewport className="fixed inset-0 z-40 flex">
          <Drawer.Popup className="h-full w-[280px] max-w-[85vw] border-r border-line bg-bg outline-none [transform:translateX(var(--drawer-swipe-movement-x,0px))] transition-transform duration-300 ease-[var(--ease-drawer)] data-[ending-style]:[transform:translateX(-100%)] data-[starting-style]:[transform:translateX(-100%)] data-[swiping]:duration-0">
            <Drawer.Title className="sr-only">Navigation</Drawer.Title>
            {/* Navigating closes the drawer. */}
            {/* biome-ignore lint/a11y/noStaticElementInteractions: delegates link clicks, links stay focusable */}
            {/* biome-ignore lint/a11y/useKeyWithClickEvents: keyboard activation of links fires click too */}
            <div
              className="h-full"
              onClick={(event) => {
                if ((event.target as HTMLElement).closest("a"))
                  onOpenChange(false);
              }}
            >
              <Rail inDrawer />
            </div>
          </Drawer.Popup>
        </Drawer.Viewport>
      </Drawer.Portal>
    </Drawer.Root>
  );
}

/**
 * The app frame: rail (or bottom bar on phones), the scrolling main column,
 * and the global overlays (palette, composer, help, task panel, pickers).
 */
export function AppShell({ children }: { children: ReactNode }) {
  useLiveInvalidation();
  const [more, setMore] = useState(false);
  return (
    <ShellProvider>
      <GlobalShortcuts />
      <div className="flex h-dvh overflow-hidden">
        <aside className="hidden shrink-0 border-r border-line bg-[#0b0d12] md:block">
          <Rail />
        </aside>
        <main
          id="main"
          className="min-w-0 flex-1 overflow-y-auto overscroll-contain max-md:pb-16"
        >
          {children}
        </main>
      </div>
      <BottomBar onMore={() => setMore(true)} />
      <MoreDrawer open={more} onOpenChange={setMore} />
      <TaskPanel />
      <Composer />
      <CommandPalette />
      <HelpOverlay />
      <QuickPicker />
      <TranscriptDrop />
      <SettingsDialog />
    </ShellProvider>
  );
}
