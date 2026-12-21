import { useT } from "../i18n";
import { part } from "../lib/part";
import { useShell } from "../shell/shell-state";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { useTrackRecents } from "./recents";

const Palette = part(() => import("./CommandPalette").then((m) => m.Palette));

/**
 * ⌘K: go anywhere, act on the focused/open task, find people, tasks, projects,
 * trash, history ranges and wiki pages. Keep the results mounted through exit.
 */
export function CommandPalette() {
  useTrackRecents();
  const t = useT();
  const { paletteOpen, setPaletteOpen } = useShell();
  return (
    <Dialog
      open={paletteOpen}
      onOpenChange={setPaletteOpen}
      title={t("webKeyboard.commandsAndSearch")}
      hideTitle
      placement="top"
      className={cx(
        "overflow-hidden tabular-nums sm:w-[min(660px,calc(100vw-32px))] sm:rounded-[26px]",
        // Base UI renders the backdrop before the popup in the same portal.
        "data-[ending-style]:pointer-events-none [[role=presentation]:has(~&[data-ending-style])]:pointer-events-none",
        "motion-reduce:data-[starting-style]:translate-y-0 motion-reduce:data-[starting-style]:scale-100 motion-reduce:data-[ending-style]:translate-y-0 motion-reduce:data-[ending-style]:scale-100",
      )}
    >
      <Palette close={() => setPaletteOpen(false)} />
    </Dialog>
  );
}
