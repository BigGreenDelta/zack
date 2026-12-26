import type { ComponentType } from "react";
import type { PlainKey } from "../i18n";
import type { ShortcutId } from "../keyboard/shortcuts";
import type { FileRoutesByTo } from "../routeTree.gen";
import { taskPageNumber } from "../tasks/task-link";
import {
  IconAgent,
  IconAll,
  IconAsse,
  IconBacklog,
  IconBulb,
  IconClock,
  IconFolder,
  IconHistory,
  IconInbox,
  IconKey,
  IconPin,
  IconTeam,
  IconToday,
  IconWiki,
} from "../ui/icons";

export type NavItem = {
  to: keyof FileRoutesByTo;
  /** `/` shows everybody's tasks, or my day. */
  search?: { heute: true };
  /** A message key: the bar, the palette and the menu translate it. */
  label: PlainKey;
  icon: ComponentType<{ size?: number; className?: string }>;
  shortcut?: ShortcutId;
  /** One line for the tooltip: what this place is for. */
  hint?: PlainKey;
};

/**
 * The four places in the bar. Everything you do every day is one of them;
 * what waits for you lies beside the tasks (`inbox/Stack.tsx`).
 */
// biome-ignore format: one destination per line keeps additions to one line
export const navTabs: NavItem[] = [
  { to: "/", label: "nav.tasks", icon: IconAll, shortcut: "nav.alle", hint: "nav.allHint" },
  { to: "/wiki", label: "nav.wiki", icon: IconWiki, shortcut: "nav.wiki", hint: "nav.wikiHint" },
  { to: "/projekte", label: "nav.projects", icon: IconFolder, shortcut: "nav.projekte", hint: "nav.projectsHint" },
  { to: "/verlauf", label: "nav.history", icon: IconHistory, shortcut: "nav.verlauf", hint: "nav.historyHint" },
];

/**
 * Everything else, behind the one menu at the end of the bar. Each keeps its
 * route, its `g` key and its palette entry. A new destination is one line
 * here (and its key in `keyboard/shortcuts.ts`).
 */
// biome-ignore format: one destination per line keeps additions to one line
export const navPlaces: NavItem[] = [
  { to: "/", search: { heute: true }, label: "nav.today", icon: IconToday, shortcut: "nav.heute", hint: "nav.todayHint" },
  { to: "/inbox", label: "nav.inbox", icon: IconInbox, shortcut: "nav.inbox", hint: "nav.inboxHint" },
  { to: "/backlog", label: "nav.backlog", icon: IconBacklog, shortcut: "nav.backlog", hint: "nav.backlogHint" },
  { to: "/pinnwand", label: "nav.pinboard", icon: IconPin, shortcut: "nav.pinnwand", hint: "nav.pinboardHint" },
  { to: "/team", label: "nav.team", icon: IconTeam, shortcut: "nav.team", hint: "nav.teamHint" },
  { to: "/agents", label: "nav.agents", icon: IconAgent, shortcut: "nav.agents", hint: "nav.agentsHint" },
  { to: "/zeit", label: "nav.time", icon: IconClock, shortcut: "nav.zeit", hint: "nav.timeHint" },
  { to: "/ideen", label: "nav.ideas", icon: IconBulb, shortcut: "nav.ideen", hint: "nav.ideasHint" },
  { to: "/asse", label: "nav.aces", icon: IconAsse, shortcut: "nav.asse" },
  { to: "/schluessel", label: "nav.keys", icon: IconKey, hint: "nav.keysHint" },
];
export const allNav = [...navTabs, ...navPlaces];

/** One name per place, also where two share a route. */
export const navId = (item: NavItem) =>
  item.search ? `${item.to}?heute` : item.to;

/** The tab that is lit for `path`; none on a place behind the menu. */
export function activeTab(path: string): NavItem["to"] | undefined {
  if (
    path === "/" ||
    path === "/alle" ||
    path === "/inbox" ||
    taskPageNumber(path)
  )
    return "/";
  return navTabs.find(
    (item) =>
      item.to !== "/" && (path === item.to || path.startsWith(`${item.to}/`)),
  )?.to;
}
