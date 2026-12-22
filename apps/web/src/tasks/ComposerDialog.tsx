import { useLocation } from "@tanstack/react-router";
import { useT } from "../i18n";
import { EarlyField, part } from "../lib/part";
import { useShell } from "../shell/shell-state";
import { Dialog } from "../ui/Dialog";

const ComposerForm = part(
  () => import("./Composer").then((m) => m.ComposerForm),
  <EarlyField
    label="capture.title"
    className="mx-6 my-5 bg-transparent text-title text-text outline-none"
  />,
);

/**
 * New task: title first over smoked glass. Enter creates, Ctrl/⌘+Enter creates
 * and stays open. Typing `@person`, `#project`, `!prio`, or natural dates
 * (`morgen`, `fr`, `14:00`, `in 3 Tagen`, `jeden Montag`) sets fields inline;
 * Tab accepts a date chip and Backspace dissolves it.
 */
export function Composer() {
  const t = useT();
  const { composer, closeComposer } = useShell();
  const path = useLocation({ select: (location) => location.pathname });
  return (
    <Dialog
      open={!!composer}
      onOpenChange={(open) => !open && closeComposer()}
      title={t("capture.title")}
      hideTitle
      animated={!composer?.instant}
      placement="dock"
      className="w-[min(660px,calc(100vw-32px))] rounded-[28px] max-sm:flex max-sm:max-h-[calc(100dvh-var(--keyboard)-var(--safe-top)-16px)] max-sm:flex-col sm:bottom-6"
    >
      {composer && (
        <ComposerForm
          seed={{
            pinnwand: path === "/pinnwand",
            backlog: path === "/backlog",
            ...composer,
          }}
          onClose={closeComposer}
        />
      )}
    </Dialog>
  );
}
