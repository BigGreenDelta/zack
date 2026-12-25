import { useRouter, useSearch } from "@tanstack/react-router";
import { useCallback, useEffect, useRef } from "react";
import { useT } from "../i18n";
import { part } from "../lib/part";
import { Dialog } from "../ui/Dialog";
import { useNarrow } from "../ui/media";
import { answerSettings, closeSettings, showSettings } from "./settings-place";

const SettingsBody = part(() =>
  import("./SettingsWindow").then((m) => m.SettingsWindow),
);

let requestOpen: (() => void) | undefined;

/** Opens Settings from the rail, command palette, or an Inbox action. */
export const openSettings = () => requestOpen?.();

/** Settings: name and handle (stored on the actor), look and sounds (this device), push, sign out. */
export function SettingsDialog() {
  const t = useT();
  const router = useRouter();
  const search = useRef<HTMLInputElement>(null);
  // A phone would raise its keyboard over the list.
  const narrow = useNarrow();
  const isOpen = useSearch({
    strict: false,
    select: (search) => search.settings !== undefined,
  });
  const setOpen = useCallback(
    (open: boolean) =>
      open ? showSettings(router, true) : closeSettings(router),
    [router],
  );
  useEffect(() => {
    requestOpen = () => setOpen(true);
    const quiet = answerSettings((section, mark) =>
      showSettings(router, section, mark),
    );
    return () => {
      requestOpen = undefined;
      quiet();
    };
  }, [router, setOpen]);
  return (
    <Dialog
      open={isOpen}
      onOpenChange={setOpen}
      title={t("settings.title")}
      initialFocus={narrow ? undefined : search}
      className="h-[760px] sm:w-[min(1040px,calc(100vw-32px))]"
    >
      {isOpen && <SettingsBody close={() => setOpen(false)} search={search} />}
    </Dialog>
  );
}
