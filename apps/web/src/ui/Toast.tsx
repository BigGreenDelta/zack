import { useLocation } from "@tanstack/react-router";
import { t } from "@zack/i18n";
import {
  type CSSProperties,
  useEffect,
  useRef,
  useSyncExternalStore,
} from "react";
import { Toaster as SonnerToaster, toast as sonner } from "sonner";
import { documentLanguage } from "../i18n";
import { useClassic } from "../settings/view";
import { Kbd } from "./Kbd";
import { usePhone } from "./media";

/**
 * Something docked at the bottom (the composer) is open: on phones toasts move
 * to the top so they never cover its controls; on desktop toasts stay anchored
 * at bottom-right clear of both the centred composer and top header actions.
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
 * The detail panel is open: on a phone toasts sit just above its comment field.
 */
export function takePanel() {
  panelOpen += 1;
  notify();
  return () => {
    panelOpen -= 1;
    notify();
  };
}
/** A modal dialog is open: on a phone, where it rises from the bottom, toasts move to the top. */
let modalOpen = 0;
export function takeModal() {
  modalOpen += 1;
  notify();
  return () => {
    modalOpen -= 1;
    notify();
  };
}
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};

const transientToasts = new Set<string | number>();

function trackTransient(
  id: string | number,
  options?: { id?: string | number; duration?: number },
) {
  const isSourceProgress =
    typeof options?.id === "string" && options.id.startsWith("source-");
  if (!isSourceProgress && options?.duration !== Number.POSITIVE_INFINITY) {
    transientToasts.add(id);
  }
  return id;
}

/**
 * The one toaster: above the desks on the left on desktop (away from the
 * composer, the pile and the panel), in Classic on the right, and above the
 * desks or the dock on phones. Clears
 * transient toasts on route navigation so stale notices never stick across pages.
 */
export function Toaster() {
  const phone = usePhone();
  const pathname = useLocation({ select: (location) => location.pathname });
  const prevPath = useRef(pathname);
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
  const modal = useSyncExternalStore(
    subscribe,
    () => modalOpen > 0,
    () => false,
  );

  useEffect(() => {
    if (prevPath.current === pathname) return;
    prevPath.current = pathname;
    for (const id of transientToasts) sonner.dismiss(id);
    transientToasts.clear();
    newestUndo = undefined;
  }, [pathname]);

  const topOnPhone = phone && (docked || modal);
  const classic = useClassic();
  return (
    <SonnerToaster
      position={
        topOnPhone
          ? "top-center"
          : phone
            ? "bottom-center"
            : classic
              ? "bottom-right"
              : "bottom-left"
      }
      offset={
        phone
          ? 16
          : classic
            ? {
                bottom: "calc(var(--desks) + 24px)",
                // Left of the open panel, which takes that corner.
                right: panel ? 514 : 24,
              }
            : pathname === "/team"
              ? // Clear of my desk and whoever stands there.
                { bottom: 34, left: "calc(max(18px, 50vw - 680px) + 426px)" }
              : { bottom: "calc(var(--desks) + 24px)", left: 34 }
      }
      mobileOffset={
        topOnPhone
          ? { top: 16 }
          : { bottom: panel && phone ? 76 : "calc(var(--dock) + 12px)" }
      }
      gap={8}
      style={{ "--width": "344px" } as CSSProperties}
      visibleToasts={3}
      toastOptions={{
        unstyled: true,
        classNames: {
          toast:
            "glass-float flex min-h-11 w-[min(344px,calc(100vw-32px))] items-center gap-3 rounded-[22px] bg-popover py-1.5 pr-1.5 pl-[18px] text-[14.5px] font-medium text-text",
          content: "min-w-0 flex-1 py-1",
          title: "font-medium",
          // i18n-ignore: CSS class names
          description: "truncate font-normal text-text-2",
          actionButton:
            "press ml-auto inline-flex h-8 shrink-0 items-center gap-2 rounded-full bg-fill-3 px-3 text-meta font-semibold text-text shadow-[inset_0_1px_0_rgb(255_255_255/0.16)] hover-fine:bg-contrast/20",
          error:
            "!shadow-[inset_0_0_0_1px_rgb(from_var(--color-glut)_r_g_b/0.5),var(--shadow-float)]",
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
export function undoToast(message: string, undo: () => void, shortcut = true) {
  let ran = false;
  const run = () => {
    if (ran) return;
    ran = true;
    if (newestUndo?.run === run) newestUndo = undefined;
    sonner.dismiss(id);
    transientToasts.delete(id);
    undo();
  };
  const id = trackTransient(
    sonner(message, {
      duration: 6000,
      action: {
        label: (
          <>
            {t(documentLanguage(), "webUi.undo")}{" "}
            {shortcut && <Kbd shortcut="undo" />}
          </>
        ),
        onClick: run,
      },
    }),
  );
  if (shortcut) newestUndo = { run, expires: Date.now() + 6000 };
  return id;
}

const wrappedToast = Object.assign(
  (...args: Parameters<typeof sonner>) =>
    trackTransient(sonner(...args), args[1]),
  sonner,
  {
    success: (...args: Parameters<typeof sonner.success>) =>
      trackTransient(sonner.success(...args), args[1]),
    error: (...args: Parameters<typeof sonner.error>) =>
      trackTransient(sonner.error(...args), args[1]),
    info: (...args: Parameters<typeof sonner.info>) =>
      trackTransient(sonner.info(...args), args[1]),
    warning: (...args: Parameters<typeof sonner.warning>) =>
      trackTransient(sonner.warning(...args), args[1]),
    message: (...args: Parameters<typeof sonner.message>) =>
      trackTransient(sonner.message(...args), args[1]),
  },
) as typeof sonner;

export const toast = wrappedToast;
