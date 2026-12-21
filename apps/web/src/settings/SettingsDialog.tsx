import { useRouter, useSearch } from "@tanstack/react-router";
import { useCallback, useEffect } from "react";
import { useT } from "../i18n";
import { part } from "../lib/part";
import { Dialog } from "../ui/Dialog";

const SettingsBody = part(() =>
  import("./Settings").then((m) => m.SettingsBody),
);

declare module "@tanstack/react-router" {
  interface HistoryState {
    settingsPushed?: true;
  }
}

let requestOpen: (() => void) | undefined;

/** Opens Settings from the rail, command palette, or an Inbox action. */
export const openSettings = () => requestOpen?.();

function useSetSettingsOpen() {
  const router = useRouter();
  return useCallback(
    (open: boolean) => {
      if (open && router.latestLocation.search.settings === true) return;
      if (!open && router.history.location.state.settingsPushed) {
        router.history.back();
        return;
      }

      void router.navigate({
        to: ".",
        search: (previous) => ({
          ...previous,
          settings: open ? true : undefined,
        }),
        hash: true,
        state: (previous) => ({
          ...previous,
          settingsPushed: open ? true : undefined,
        }),
        replace: !open,
        resetScroll: false,
      });
    },
    [router],
  );
}

/** Settings: name and handle (stored on the actor), look and sounds (this device), push, sign out. */
export function SettingsDialog() {
  const t = useT();
  const isOpen = useSearch({
    strict: false,
    select: (search) => search.settings === true,
  });
  const setOpen = useSetSettingsOpen();
  useEffect(() => {
    requestOpen = () => setOpen(true);
    return () => {
      requestOpen = undefined;
    };
  }, [setOpen]);
  return (
    <Dialog
      open={isOpen}
      onOpenChange={setOpen}
      title={t("settings.title")}
      className="w-[min(460px,calc(100vw-32px))]"
    >
      {isOpen && <SettingsBody close={() => setOpen(false)} />}
    </Dialog>
  );
}
