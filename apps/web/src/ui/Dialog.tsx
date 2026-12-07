import { Dialog as Base } from "@base-ui/react/dialog";
import { Drawer } from "@base-ui/react/drawer";
import type { ReactNode, RefObject } from "react";
import { type Scope, useScope } from "../keyboard/registry";
import { cx } from "./cx";
import { useMetalMotion } from "./metal-budget";

type DialogProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Accessible title. Rendered visibly unless `hideTitle`. */
  title: string;
  hideTitle?: boolean;
  description?: string;
  children: ReactNode;
  className?: string;
  initialFocus?: RefObject<HTMLElement | null>;
  /**
   * Opening animation. Off for things opened by keyboard many times a day
   * (palette); a short scale-in for occasional dialogs.
   */
  animated?: boolean;
  /** Vertical placement: centered, or near the top like a command bar. */
  placement?: "center" | "top";
  /** A slowly turning chrome ring: reserved for the composer. */
  metal?: boolean;
};

/**
 * A modal dialog on glass. While open, page shortcuts are muted: the
 * registry's `modal` scope is active.
 */
export function Dialog({
  open,
  onOpenChange,
  title,
  hideTitle = false,
  description,
  children,
  className,
  initialFocus,
  animated = true,
  placement = "center",
  metal = false,
}: DialogProps) {
  useScope("modal", open);
  const motion = useMetalMotion(open && metal, 10);
  return (
    <Base.Root open={open} onOpenChange={onOpenChange}>
      <Base.Portal>
        <Base.Backdrop
          className={cx(
            "fixed inset-0 z-40 bg-black/45",
            animated &&
              "transition-opacity duration-150 data-[ending-style]:opacity-0 data-[starting-style]:opacity-0",
          )}
        />
        <Base.Popup
          initialFocus={initialFocus}
          data-metal={metal ? "chrome" : undefined}
          data-animated={
            metal && motion.animate && !motion.paused ? "" : undefined
          }
          className={cx(
            metal && "metal-ring",
            "glass fixed left-1/2 z-50 w-[min(640px,calc(100vw-32px))] -translate-x-1/2 rounded-panel text-text outline-none",
            placement === "top" ? "top-[12vh]" : "top-1/2 -translate-y-1/2",
            animated &&
              "transition-[transform,opacity] duration-200 ease-[var(--ease-out)] data-[ending-style]:scale-[0.98] data-[ending-style]:opacity-0 data-[ending-style]:duration-150 data-[starting-style]:scale-[0.98] data-[starting-style]:opacity-0 motion-reduce:data-[starting-style]:scale-100",
            className,
          )}
        >
          <Base.Title
            className={
              hideTitle ? "sr-only" : "px-5 pt-5 text-panel font-medium"
            }
          >
            {title}
          </Base.Title>
          {description && (
            <Base.Description className="px-5 pt-1 text-meta text-text-2">
              {description}
            </Base.Description>
          )}
          {children}
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}

/**
 * A panel that slides in from the right (480 px) over a glass backdrop.
 * Becomes a full-width sheet on phones and can be swiped away.
 */
export function Sheet({
  open,
  onOpenChange,
  title,
  children,
  scope = "panel",
  onClosed,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  children: ReactNode;
  scope?: Scope;
  /** Called after the closing animation finished. */
  onClosed?: () => void;
}) {
  useScope(scope, open);
  return (
    <Drawer.Root
      open={open}
      onOpenChange={onOpenChange}
      swipeDirection="right"
      onOpenChangeComplete={(next) => {
        if (!next) onClosed?.();
      }}
    >
      <Drawer.Portal>
        <Drawer.Backdrop className="fixed inset-0 z-30 bg-[rgb(5_6_9/0.55)] opacity-[calc(1-var(--drawer-swipe-progress,0))] backdrop-blur-[2px] transition-opacity duration-300 ease-[var(--ease-drawer)] data-[ending-style]:opacity-0 data-[starting-style]:opacity-0 data-[swiping]:duration-0" />
        <Drawer.Viewport className="fixed inset-0 z-30 flex justify-end">
          <Drawer.Popup className="glass relative flex h-full w-full max-w-[480px] flex-col overflow-hidden rounded-none border-y-0 border-r-0 outline-none [transform:translateX(var(--drawer-swipe-movement-x,0px))] transition-transform duration-300 ease-[var(--ease-drawer)] data-[ending-style]:[transform:translateX(100%)] data-[ending-style]:duration-200 data-[starting-style]:[transform:translateX(100%)] data-[swiping]:duration-0 data-[swiping]:select-none sm:rounded-l-panel motion-reduce:transition-opacity motion-reduce:data-[ending-style]:opacity-0 motion-reduce:data-[starting-style]:opacity-0 motion-reduce:data-[ending-style]:[transform:none] motion-reduce:data-[starting-style]:[transform:none]">
            <Drawer.Title className="sr-only">{title}</Drawer.Title>
            {children}
          </Drawer.Popup>
        </Drawer.Viewport>
      </Drawer.Portal>
    </Drawer.Root>
  );
}

export const SheetClose = Drawer.Close;
export const DialogClose = Base.Close;
