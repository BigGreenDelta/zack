import type { Translate } from "../../i18n";
import type { Card } from "../contract";
import type { InboxItem } from "../model";

export function choreCard(
  item: InboxItem,
  t: Translate,
  actors: ReadonlyMap<string, { handle: string }>,
  projects: ReadonlyMap<string, { name: string }>,
  decide: (id: string, allow: boolean) => Promise<unknown>,
): Card | null {
  const meta = item.meta;
  if (
    item.action !== "chore-access" ||
    meta?.kind !== "chore_access" ||
    typeof meta.id !== "string"
  )
    return null;
  const { id } = meta;
  // Handles can change while the card is in the pile.
  const agent =
    (typeof meta.agentId === "string" && actors.get(meta.agentId)?.handle) ||
    String(meta.agent);
  const project = item.projectId && projects.get(item.projectId)?.name;
  const title =
    meta.access === "enable"
      ? t("serverInbox.choresEnable", { agent })
      : meta.access === "view" && project
        ? t("serverInbox.choresView", { agent, project })
        : meta.access === "work" && typeof meta.connectionName === "string"
          ? t("serverInbox.choresWork", {
              agent,
              connection: meta.connectionName,
            })
          : (item.title ?? t("webAgents.choreTitle"));
  return {
    key: item.card,
    type: "notice",
    at: item.createdAt,
    items: [item],
    eyebrow: t("webAgents.choreRequestTitle"),
    title,
    options: [true, false].map((allow) => ({
      label: t(allow ? "webAgents.choreAllow" : "webInbox.decline"),
      tone: allow ? "primary" : "plain",
      swipe: allow ? "right" : "left",
      arm: true,
      undo: "none",
      run: () => decide(id, allow),
    })),
  };
}
