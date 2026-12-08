import { Drawer } from "@base-ui/react/drawer";
import { type ReactNode, useRef, useState } from "react";
import { useScope, useShortcut } from "../keyboard/registry";
import { useShell } from "../shell/shell-state";
import { useTaskActions } from "../tasks/actions";
import { Button } from "../ui/Button";
import { IconWiki } from "../ui/icons";
import { takeWikiUndo } from "./actions";
import { DocTree } from "./DocTree";
import { useWide } from "./layout-state";

/**
 * The wiki frame: the document tree on the left of the content area (a
 * drawer below 1024 px) and the page on the right.
 */
export function WikiLayout({
  current,
  children,
}: {
  current?: string;
  children: (treeButton: ReactNode) => ReactNode;
}) {
  const searchRef = useRef<HTMLInputElement>(null);
  const [drawer, setDrawer] = useState(false);
  const shell = useShell();
  const tasks = useTaskActions();
  const wide = useWide();
  useScope("modal", drawer);

  useShortcut("search", () => {
    const field = searchRef.current;
    if (field && field.offsetParent !== null) field.focus();
    else shell.setPaletteOpen(true);
  });
  useShortcut(
    "undo",
    () => {
      const undo = takeWikiUndo();
      if (undo) undo();
      else tasks.undo();
    },
    { scope: ["app", "panel"] },
  );

  const treeButton = (
    <Button
      variant="ghost"
      square
      aria-label="Dokumente"
      icon={<IconWiki />}
      onClick={() => setDrawer(true)}
      className="-ml-2 min-[1600px]:hidden"
    />
  );

  // The page column keeps the left edge every destination has; the tree
  // sits in the free space at the right when there is room, else in a drawer.
  return (
    <div className="relative min-h-full">
      <div className="min-w-0">{children(treeButton)}</div>
      {wide && (
        <aside className="absolute inset-y-0 right-0 w-[264px] border-l border-line bg-[rgb(8_10_24/0.26)] max-[1599px]:hidden">
          <div className="sticky top-0 flex h-dvh flex-col pt-5">
            <DocTree current={current} searchRef={searchRef} />
          </div>
        </aside>
      )}
      <Drawer.Root open={drawer} onOpenChange={setDrawer} swipeDirection="left">
        <Drawer.Portal>
          <Drawer.Backdrop className="fixed inset-0 z-40 bg-[rgb(2_3_9/0.6)] opacity-[calc(1-var(--drawer-swipe-progress,0))] transition-opacity duration-300 data-[ending-style]:opacity-0 data-[starting-style]:opacity-0 data-[swiping]:duration-0" />
          <Drawer.Viewport className="fixed inset-0 z-40 flex p-2">
            <Drawer.Popup className="glass-sheet rim relative flex h-full w-[320px] max-w-[88vw] flex-col overflow-hidden rounded-[26px] bg-[rgb(14_17_31/0.86)] pt-[calc(16px+var(--safe-top))] pb-[var(--safe-bottom)] outline-none [transform:translateX(var(--drawer-swipe-movement-x,0px))] transition-transform duration-[420ms] ease-[var(--ease-out)] data-[ending-style]:[transform:translateX(calc(-100%-16px))] data-[ending-style]:duration-[240ms] data-[starting-style]:[transform:translateX(calc(-100%-16px))] data-[swiping]:duration-0 motion-reduce:transition-none">
              <Drawer.Title className="sr-only">Dokumente</Drawer.Title>
              <DocTree current={current} onNavigate={() => setDrawer(false)} />
            </Drawer.Popup>
          </Drawer.Viewport>
        </Drawer.Portal>
      </Drawer.Root>
    </div>
  );
}
