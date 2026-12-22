import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { reconnectAction } from "@zack/core/inbox-cards";
import { promptQuery } from "../../agents/queries";
import { useLanguage, useT } from "../../i18n";
import { useTaskActions } from "../../tasks/actions";
import { toast } from "../../ui/Toast";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A new or ended agent connection: to be read, nothing to decide. It sits in
 * the Notiert list; its row opens the agents page or marks it read. Its words are in the webInbox catalogue.
 * An agent that lost its sign-in waits in the pile instead: the one step is
 * the connect prompt, copied right here.
 */

function groupKey(item: InboxItem) {
  return item.kind === "agent_connected" ? item.card : null;
}

function useCards(items: InboxItem[]): Card[] {
  const t = useT();
  const actions = useTaskActions();
  const navigate = useNavigate();
  const { data } = useQuery({
    ...promptQuery(useLanguage()),
    enabled: items.some((item) => item.action === reconnectAction),
  });
  return items
    .filter((item) => item.kind === "agent_connected")
    .map((item) => {
      const lost = item.action === reconnectAction;
      const clear = (undoLabel: string) =>
        actions.run({
          name: "inbox.clear",
          input: { id: item.id, action: "read" },
          undoLabel,
        });
      const copy: CardOption = {
        label: t("agentsConnect.copy"),
        tone: "primary",
        swipe: "right",
        disabled: !data,
        run: async () => {
          try {
            await navigator.clipboard.writeText(data?.prompt ?? "");
          } catch (error) {
            toast.error(t("agentsConnect.copyError"));
            throw error;
          }
          return clear(t("agentsConnect.copied"));
        },
      };
      return {
        key: item.card,
        type: "agent_connected",
        at: item.createdAt,
        eyebrow: t(
          lost ? "webInbox.agentLostEyebrow" : "webInbox.agentEyebrow",
        ),
        title: item.title ?? t("webInbox.agentFallbackTitle"),
        open: () => void navigate({ to: "/agents" }),
        options: [
          ...(lost ? [copy] : []),
          {
            label: t("webInbox.markRead"),
            swipe: lost ? "left" : "right",
            run: () => clear(t("webInbox.markedRead")),
          },
        ],
        items: [item],
      };
    });
}

export const cardType: CardType = {
  id: "agent_connected",
  groupKey,
  useCards,
};
