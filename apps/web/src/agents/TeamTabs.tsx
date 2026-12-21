import { useNavigate } from "@tanstack/react-router";
import { type PlainKey, useT } from "../i18n";
import type { NavItem } from "../shell/nav";
import { PageTabs } from "../ui/PageTabs";

/**
 * Team's tabs: the people, their agents and what everyone did. Each tab is
 * its own address (`/team`, `/agents`, `/verlauf`), so links, `g t`, `g k`
 * and `g v` keep working; the rail shows Team for all three.
 */
export const teamTabs = [
  { id: "leute", to: "/team", label: "nav.people" },
  { id: "agents", to: "/agents", label: "nav.agents" },
  { id: "verlauf", to: "/verlauf", label: "nav.history" },
] as const satisfies readonly {
  id: string;
  to: NavItem["to"];
  label: PlainKey;
}[];

export type TeamTab = (typeof teamTabs)[number]["id"];

export function TeamTabs({ value }: { value: TeamTab }) {
  const t = useT();
  const navigate = useNavigate();
  return (
    <PageTabs
      label={t("nav.team")}
      tabs={teamTabs.map(({ id, label }) => ({ id, label: t(label) }))}
      value={value}
      onChange={(id) => {
        const tab = teamTabs.find((item) => item.id === id);
        if (tab) void navigate({ to: tab.to });
      }}
    />
  );
}
