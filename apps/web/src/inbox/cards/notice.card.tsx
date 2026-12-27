import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import {
  pageCard,
  reconnectAction,
  unreadMeeting,
} from "@zack/core/inbox-cards";
import { agentLink } from "../../agents/sign-in-links";
import { useT } from "../../i18n";
import { errorText } from "../../lib/api";
import { openSettingsAt } from "../../settings/settings-place";
import { useActors, useProjects } from "../../shell/data";
import { useOpenTask } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import { toast } from "../../ui/Toast";
import { draftPage } from "../../wiki/all-pages";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";
import { choreCard } from "./chore-access";

/**
 * A notice from the background AI to the owner: up to three sentences, to be
 * read, nothing to decide. It sits in the Notiert list; its row opens the
 * settings or marks the notice read. Its words are in the webInbox catalogue.
 * One that Google Meet stopped (`action: "reconnect"`) waits in the pile: the
 * step is on the Meetings page, and the card goes by itself once it works.
 */

/** A meeting nobody has read is listed as a notice for older apps; its card is the meeting's. */
const own = (item: InboxItem) =>
  item.kind === "notice" && !unreadMeeting(item) && !pageCard(item.meta);

function groupKey(item: InboxItem) {
  return own(item) ? item.card : null;
}

function useCards(items: InboxItem[]): Card[] {
  const t = useT();
  const actions = useTaskActions();
  const navigate = useNavigate();
  const client = useQueryClient();
  const openTask = useOpenTask();
  const actors = useActors();
  const projects = useProjects();
  return items.filter(own).map((item) => {
    const request = choreCard(
      item,
      t,
      actors.byId,
      projects.byId,
      (id, allow) =>
        actions.run({ name: "ai.chore_decide", input: { id, allow } }),
    );
    if (request)
      return typeof item.meta?.connection === "string"
        ? { ...request, open: () => void navigate(agentLink(item.meta)) }
        : request;
    const google = item.action === reconnectAction;
    const openDraft = async () => {
      if (item.task != null) return openTask(item.task);
      const { ideaNum, assetId, contactId, project, routineId } =
        item.meta ?? {};
      if (typeof ideaNum === "number")
        return navigate({ to: "/ideen/$ref", params: { ref: `I-${ideaNum}` } });
      if (typeof assetId === "string")
        return navigate({ to: "/asse", search: { ass: assetId } });
      if (typeof contactId === "string" && typeof project === "string")
        return navigate({
          to: "/projekte/$slug",
          params: { slug: project },
          search: { tab: "crm", kontakt: contactId },
        });
      if (typeof routineId === "string")
        return navigate({
          to: "/",
          search: { routinen: true },
          hash: routineId,
        });
      const id = item.meta?.docId;
      if (typeof id !== "string" || !id) return openSettingsAt("agent-rules");
      try {
        const page = await draftPage(client, id);
        if (page)
          await navigate({ to: "/wiki/$slug", params: { slug: page.slug } });
        else toast.error(t("publish.missing"));
      } catch (error) {
        toast.error(errorText(error));
      }
    };
    const toMeetings = () => void navigate({ to: "/meetings" });
    return {
      key: item.card,
      type: "notice",
      at: item.createdAt,
      eyebrow: t(google ? "webInbox.googleEyebrow" : "webInbox.noticeEyebrow"),
      title: item.title ?? t("webInbox.noticeFallbackTitle"),
      body:
        google && typeof item.meta?.detail === "string"
          ? item.meta.detail
          : undefined,
      ask: google ? t("webInbox.googleAsk") : undefined,
      open:
        item.meta?.kind === "text_draft"
          ? openDraft
          : google
            ? toMeetings
            : item.action === "source-secrets"
              ? () =>
                  void navigate({
                    to: "/wiki/saved/$id",
                    params: { id: String(item.meta?.source) },
                  })
              : () =>
                  openSettingsAt(
                    item.action === "telegram" ? "telegram" : "background-ai",
                  ),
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
