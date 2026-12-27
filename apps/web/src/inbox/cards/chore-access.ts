import type { Translate } from "../../i18n";
import { toast } from "../../ui/Toast";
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
  const names = Array.isArray(meta.projects)
    ? meta.projects.map((id) => projects.get(id)?.name)
    : [];
  function enableTitle() {
    if (names.length && names.every(Boolean))
      return t("webAgents.choreInProjects", {
        agent,
        projects: names.join(", "),
      });
    if (meta?.selected === true)
      return t("serverInbox.choresSelected", { agent });
    if (meta?.selected === false) return t("serverInbox.choresAll", { agent });
    return t("serverInbox.choresEnable", { agent });
  }
  const title =
    meta.access === "enable"
      ? enableTitle()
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
      run: async () => {
        const result = await decide(id, allow);
        if (
          allow &&
          result &&
          typeof result === "object" &&
          "state" in result &&
          result.state === "allowed"
        )
          toast(
            t(
              meta.access === "work"
                ? "webAgents.choreWorkAllowed"
                : meta.access === "view"
                  ? "webAgents.choreViewAllowed"
                  : "webAgents.choreEnabled",
              { agent },
            ),
          );
        return result;
      },
    })),
  };
}
