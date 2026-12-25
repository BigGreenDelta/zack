import { type Language, translator } from "@zack/i18n";

type Side = Record<string, unknown> | null;

/** Changes of rights in words, for the owner's history. */
export function describeGroups(
  op: string,
  before: Side,
  after: Side,
  language: Language,
) {
  const t = translator(language);
  const text = (side: Side, key: string) => String(side?.[key] ?? "");
  const row = after ?? before;
  const group = text(row, "group");
  switch (op) {
    case "group.create":
      return { text: t("groups.historyCreate", { group }) };
    case "group.rename":
      return {
        text: t("groups.historyRename", { from: text(before, "group"), group }),
      };
    case "group.delete":
      return { text: t("groups.historyDelete", { group }) };
    case "group.member":
      return {
        text: t(after ? "groups.historyJoin" : "groups.historyLeave", {
          person: text(row, "person"),
          group,
        }),
      };
    case "access.limit": {
      const agent = `@${text(row, "agent")}`;
      const projects = Array.isArray(after?.projects) ? after.projects : [];
      return {
        text: !after?.own
          ? t("groups.historyAgentSame", { agent })
          : projects.length
            ? t("groups.historyAgentOnly", {
                agent,
                projects: projects.join(", "),
              })
            : t("groups.historyAgentNone", { agent }),
      };
    }
    default: {
      const level = text(after, "level");
      if (level === "parent")
        return {
          text: t("groups.historyParent", { project: text(row, "project") }),
        };
      return {
        text: t(
          level === "admin"
            ? "groups.historyAdmin"
            : level === "edit"
              ? "groups.historyEdit"
              : level === "view"
                ? "groups.historyView"
                : "groups.historyNone",
          { project: text(row, "project"), group },
        ),
      };
    }
  }
}
