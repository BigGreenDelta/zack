import { type CSSProperties, useSyncExternalStore } from "react";
import { Toaster as SonnerToaster, toast as sonner } from "sonner";
import { Kbd } from "./Kbd";
import { usePhone } from "./media";

/**
 * Something docked at the bottom (the composer) is open: toasts move to the
 * top so they never cover its controls.
 */
let bottomTaken = 0;
let panelOpen = 0;
const listeners = new Set<() => void>();
const notify = () => {
  for (const listener of listeners) listener();
};
export function takeBottom() {
  bottomTaken += 1;
  notify();
  return () => {
    bottomTaken -= 1;
    notify();
  };
}
/**
 * The detail panel is open: on a wide screen toasts centre in the space left
 * of it; on a phone, where it fills the screen, they sit just above its
 * comment field, over content that scrolls, never over a control.
 */
export function takePanel() {
  panelOpen += 1;
  notify();
  return () => {
    panelOpen -= 1;
    notify();
  };
}
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};

/**
 * The one toaster: a lens of glass at the bottom centre of the work surface
 * (right of the rail), above the phone dock.
 */
export function Toaster() {
  const phone = usePhone();
  const panel = useSyncExternalStore(
    subscribe,
    () => panelOpen > 0,
    () => false,
  );
  const docked = useSyncExternalStore(
    subscribe,
    () => bottomTaken > 0,
    () => false,
  );
  const top = docked;
  return (
    <SonnerToaster
      position={top ? "top-center" : "bottom-center"}
      offset={24}
      mobileOffset={top ? { top: 16 } : { bottom: panel && phone ? 76 : 108 }}
      gap={8}
      // Sonner's list is as wide as the toast, so the toast is centred too.
      style={
        {
          "--width": "420px",
          // The panel is 480 px wide plus its 10 px margin.
          "--toast-room": panel ? "490px" : "0px",
        } as CSSProperties
      }
      visibleToasts={3}
      toastOptions={{
        unstyled: true,
        classNames: {
          toast:
            "glass-float flex min-h-11 w-[min(420px,calc(100vw-32px))] items-center gap-3 rounded-[22px] bg-[rgb(24_28_48/0.82)] py-1.5 pr-1.5 pl-[18px] text-[14.5px] font-medium text-text",
          content: "min-w-0 flex-1 py-1",
          title: "font-medium",
          description: "font-normal text-text-2",
          actionButton:
            "press ml-auto inline-flex h-8 shrink-0 items-center gap-2 rounded-full bg-fill-3 px-3 text-meta font-semibold text-text shadow-[inset_0_1px_0_rgb(255_255_255/0.16)] hover-fine:bg-white/20",
          error:
            "!shadow-[inset_0_0_0_1px_rgb(255_111_74/0.5),var(--shadow-float)]",
        },
      }}
    />
  );
}

let newestUndo: { run: () => void; expires: number } | undefined;

export function undoVisibleToast() {
  if (!newestUndo || newestUndo.expires < Date.now()) return false;
  newestUndo.run();
  return true;
}

/** A toast with an undo action; the `Z` key does the same. */
export function undoToast(message: string, undo: () => void) {
  let ran = false;
  const run = () => {
    if (ran) return;
    ran = true;
    if (newestUndo?.run === run) newestUndo = undefined;
    sonner.dismiss(id);
    undo();
  };
  const id = sonner(message, {
    duration: 6000,
    action: {
      label: (
        <>
          Rückgängig <Kbd shortcut="undo" />
        </>
      ),
      onClick: run,
    },
  });
  newestUndo = { run, expires: Date.now() + 6000 };
  return id;
}

export const toast = sonner;
