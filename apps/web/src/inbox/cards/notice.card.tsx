import { useNavigate } from "@tanstack/react-router";
import { reconnectAction } from "@zack/core/inbox-cards";
import { useT } from "../../i18n";
import { openSettings } from "../../settings/SettingsDialog";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A notice from the background AI to the owner: up to three sentences, to be
 * read, nothing to decide. It sits in the Notiert list; its row opens the
 * settings or marks the notice read. Its words are in the webInbox catalogue.
 * One that Google Meet stopped (`action: "reconnect"`) waits in the pile: the
 * step is on the Meetings page, and the card goes by itself once it works.
 */

function groupKey(item: InboxItem) {
  return item.kind === "notice" ? item.card : null;
}

function useCards(items: InboxItem[]): Card[] {
  const t = useT();
  const actions = useTaskActions();
  const navigate = useNavigate();
  return items
    .filter((item) => item.kind === "notice")
    .map((item) => {
      const google = item.action === reconnectAction;
      const toMeetings = () => void navigate({ to: "/meetings" });
      return {
        key: item.card,
        type: "notice",
        at: item.createdAt,
        eyebrow: t(
          google ? "webInbox.googleEyebrow" : "webInbox.noticeEyebrow",
        ),
        title: item.title ?? t("webInbox.noticeFallbackTitle"),
        body:
          google && typeof item.meta?.detail === "string"
            ? item.meta.detail
            : undefined,
        ask: google ? t("webInbox.googleAsk") : undefined,
        open: google ? toMeetings : openSettings,
        options: [
          ...(google
            ? [
                {
                  label: t("webInbox.googleCheck"),
                  tone: "primary" as const,
                  swipe: "right" as const,
                  step: true,
                  run: async () => toMeetings(),
                },
              ]
            : []),
          {
            label: t("webInbox.markRead"),
            swipe: google ? ("left" as const) : ("right" as const),
            run: () =>
              actions.run({
                name: "inbox.clear",
                input: { id: item.id, action: "read" },
                undoLabel: t("webInbox.markedRead"),
              }),
          },
        ],
        items: [item],
      };
    });
}

export const cardType: CardType = { id: "notice", groupKey, useCards };
