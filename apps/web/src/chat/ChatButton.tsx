import { useQuery } from "@tanstack/react-query";
import { useT } from "../i18n";
import { useMac } from "../keyboard/registry";
import { IconComment } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { Tooltip } from "../ui/Tooltip";
import { channelsQuery, openChat } from "./relay";

/** ⌘J on a Mac, Ctrl J elsewhere. */
export function useChatKeys() {
  return [useMac() ? "⌘" : "Ctrl", "J"];
}

/**
 * The chat's place in the rail, beside the account: one quiet icon that
 * never lies over a page. A dot says that an agent is listening, before
 * anyone opens the chat.
 */
export function ChatButton() {
  const t = useT();
  const keys = useChatKeys();
  // Fetched quietly in the foreground; a failure only means no dot.
  const { data } = useQuery({
    ...channelsQuery,
    staleTime: 60_000,
    refetchInterval: 120_000,
    retry: false,
  });
  const live = !!data?.actors.some(
    (actor) =>
      actor.kind === "agent" && actor.listening && actor.id !== data.me,
  );
  return (
    <Tooltip
      side="right"
      content={
        <span className="flex items-center gap-2">
          {t("webShell.chat")}
          <Kbd keys={keys} />
        </span>
      }
    >
      <button
        type="button"
        aria-label={live ? t("webShell.chatListening") : t("webShell.chat")}
        aria-haspopup="dialog"
        aria-keyshortcuts="Meta+J Control+J"
        onClick={openChat}
        className="press relative flex size-8 shrink-0 items-center justify-center rounded-[10px] text-text-2 outline-none transition-[background-color,color] duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid pointer-coarse:size-11"
      >
        <IconComment size={17} />
        {live && (
          <span
            aria-hidden="true"
            className="live-dot absolute top-1.5 right-1.5 [--dot:6px]"
          />
        )}
      </button>
    </Tooltip>
  );
}
