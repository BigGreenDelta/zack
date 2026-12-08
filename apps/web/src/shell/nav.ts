import type { ComponentType } from "react";
import type { ShortcutId } from "../keyboard/shortcuts";
import {
  IconAll,
  IconAsse,
  IconBacklog,
  IconBulb,
  IconClock,
  IconFolder,
  IconHistory,
  IconInbox,
  IconPin,
  IconSpark,
  IconTeam,
  IconToday,
  IconWiki,
} from "../ui/icons";

export type NavItem = {
  to:
    | "/"
    | "/inbox"
    | "/backlog"
    | "/zeit"
    | "/pinnwand"
    | "/projekte"
    | "/alle"
    | "/ideen"
    | "/asse"
    | "/team"
    | "/wiki"
    | "/verlauf"
    | "/agents";
  label: string;
  icon: ComponentType<{ size?: number; className?: string }>;
  shortcut?: ShortcutId;
};

/** Every destination of SPEC §8, in rail order. */
export const primaryNav: NavItem[] = [
  { to: "/", label: "Heute", icon: IconToday, shortcut: "nav.heute" },
  { to: "/pinnwand", label: "Pinnwand", icon: IconPin },
  { to: "/inbox", label: "Inbox", icon: IconInbox, shortcut: "nav.inbox" },
  {
    to: "/backlog",
    label: "Backlog",
    icon: IconBacklog,
    shortcut: "nav.backlog",
  },
  { to: "/zeit", label: "Zeit", icon: IconClock, shortcut: "nav.zeit" },
];
export const projectsNav: NavItem = {
  to: "/projekte",
  label: "Projekte",
  icon: IconFolder,
  shortcut: "nav.projekte",
};
export const secondaryNav: NavItem[] = [
  { to: "/asse", label: "Asse", icon: IconAsse, shortcut: "nav.asse" },
  { to: "/alle", label: "Alle", icon: IconAll, shortcut: "nav.alle" },
  { to: "/ideen", label: "Ideen", icon: IconBulb, shortcut: "nav.ideen" },
  { to: "/team", label: "Team", icon: IconTeam, shortcut: "nav.team" },
  { to: "/wiki", label: "Wiki", icon: IconWiki, shortcut: "nav.wiki" },
  {
    to: "/verlauf",
    label: "Verlauf",
    icon: IconHistory,
    shortcut: "nav.verlauf",
  },
  { to: "/agents", label: "Agents", icon: IconSpark },
];
export const allNav = [...primaryNav, projectsNav, ...secondaryNav];
