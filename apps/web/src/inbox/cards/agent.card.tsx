import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { reassignAction, reconnectAction } from "@zack/core/inbox-cards";
import {
  formatAgentConnected,
  type SwitchedOffData,
} from "@zack/core/inbox-copy";
import { promptQuery } from "../../agents/queries";
import { agentLink } from "../../agents/sign-in-links";
import { useLanguage, useT } from "../../i18n";
import { useOpenTask } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import { toast } from "../../ui/Toast";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * A new or ended agent connection: to be read, nothing to decide. It sits in
 * the Notiert list; its row opens the agents page or marks it read. Its words are in the webInbox catalogue.
 * An agent that lost its sign-in waits in the pile instead: the one step is
 * the connect prompt, copied right here. So does what stands still since
 * someone was switched off: the one step is to open it and hand it on.
 */

function groupKey(item: InboxItem) {
  return item.kind === "agent_connected" ? item.card : null;
}

function useCards(items: InboxItem[]): Card[] {
  const t = useT();
  const actions = useTaskActions();
  const navigate = useNavigate();
  const openTask = useOpenTask();
  /** The one task, else the list the tasks are in, else the routines. */
  const openOff = ({ tasks, agent, handle }: SwitchedOffData) => {
    if (tasks.length === 1) openTask(tasks[0].num);
    else if (!tasks.length)
      void navigate({ to: "/", search: { routinen: true } });
    else if (agent) void navigate({ to: "/pinnwand" });
    else void navigate({ to: "/alle", search: { wer: handle } });
  };
  const language = useLanguage();
  const { data } = useQuery({
    ...promptQuery(language),
    enabled: items.some((item) => item.action === reconnectAction),
  });
  return items
    .filter((item) => item.kind === "agent_connected")
    .map((item) => {
      const lost = item.action === reconnectAction;
      const off =
        item.action === reassignAction ? (item.meta as SwitchedOffData) : null;
      const open = () =>
        off ? openOff(off) : void navigate(agentLink(item.meta));
      // Who was switched off is the headline, what stands still the text.
      const head =
        off &&
        formatAgentConnected({ ...off, tasks: [], routines: [] }, language);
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
          lost
            ? "webInbox.agentLostEyebrow"
            : off
              ? "webInbox.offEyebrow"
              : "webInbox.agentEyebrow",
        ),
        title: head ?? item.title ?? t("webInbox.agentFallbackTitle"),
        body: head ? item.title?.slice(head.length).trim() : undefined,
        open,
        options: [
          ...(lost ? [copy] : []),
          // Opening leaves the card: it goes when somebody took the work.
          ...(off
            ? [
                {
                  label: t("webInbox.open"),
                  tone: "primary" as const,
                  step: true,
                  run: async () => open(),
                },
              ]
            : []),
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
