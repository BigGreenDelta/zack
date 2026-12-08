import { Toaster as SonnerToaster, toast as sonner } from "sonner";
import { Kbd } from "./Kbd";

/** The one toaster: a lens of glass at the bottom, above the dock. */
export function Toaster() {
  return (
    <SonnerToaster
      position="bottom-center"
      offset={88}
      mobileOffset={{ bottom: 108 }}
      gap={8}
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
