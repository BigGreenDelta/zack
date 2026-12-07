import { Toaster as SonnerToaster, toast as sonner } from "sonner";
import { Kbd } from "./Kbd";

/** The one toaster. Glass, bottom center, out of the way of the list. */
export function Toaster() {
  return (
    <SonnerToaster
      position="bottom-center"
      offset={24}
      mobileOffset={{ bottom: 88 }}
      gap={8}
      visibleToasts={3}
      toastOptions={{
        unstyled: true,
        classNames: {
          toast:
            "glass flex w-[min(420px,calc(100vw-32px))] items-center gap-3 rounded-card px-4 py-3 text-meta text-text",
          title: "font-medium",
          description: "text-text-2",
          actionButton:
            "press ml-auto inline-flex h-7 shrink-0 items-center gap-2 rounded-control border border-line-strong bg-white/[0.05] px-2.5 text-meta font-medium text-text hover-fine:bg-white/[0.1]",
          error: "!border-danger/30",
        },
      }}
    />
  );
}

/** A toast with an undo action; the `Z` key does the same. */
export function undoToast(message: string, undo: () => void) {
  return sonner(message, {
    duration: 6000,
    action: {
      label: (
        <>
          Rückgängig <Kbd shortcut="undo" />
        </>
      ),
      onClick: undo,
    },
  });
}

export const toast = sonner;
