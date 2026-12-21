import type { ComponentType } from "react";
import type { PlainKey } from "../i18n";
import type { ShortcutId } from "../keyboard/shortcuts";
import type { FileRoutesByTo } from "../routeTree.gen";
import {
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
  IconSpark,
  IconTeam,
  IconToday,
  IconWiki,
} from "../ui/icons";

export type NavItem = {
  to: keyof FileRoutesByTo;
  /** A message key: the rail, the palette and the phone's sheet translate it. */
  label: PlainKey;
  icon: ComponentType<{ size?: number; className?: string }>;
  shortcut?: ShortcutId;
  /** One line for the tooltip: what this place is for. */
  hint?: PlainKey;
  /** The project tree hangs under this entry in the rail. */
  tree?: true;
  /** One of the five daily places: the only icons in the collapsed rail. */
  compact?: true;
  /**
   * Reached from that place (a section or tab there), not from the rail: the
   * rail lights that place instead. Its route, `g` key and palette entry stay.
   */
  under?: NavItem["to"];
  /**
   * Kept out of the rail's list: reached through the quiet "Mehr" menu at its
   * foot. Its route, `g` key and palette entry stay.
   */
  secondary?: true;
};

export type NavGroup = {
  label?: PlainKey;
  items: NavItem[];
  /** The quiet workspace group pinned to the foot of the rail. */
  footer?: true;
};

/**
 * Every destination, grouped and ordered by how often people need it. The
 * rail, the phone's "Mehr" sheet, the palette and the `g` shortcuts read this.
 * A new destination is one line in its group (and its key in
 * `keyboard/shortcuts.ts`).
 */
// biome-ignore format: one destination per line keeps additions to one line
export const navGroups: NavGroup[] = [
  {
    items: [
      { to: "/", label: "nav.today", icon: IconToday, shortcut: "nav.heute", hint: "nav.todayHint", compact: true },
      { to: "/inbox", label: "nav.inbox", icon: IconInbox, shortcut: "nav.inbox", hint: "nav.inboxHint", compact: true },
      { to: "/alle", label: "nav.tasks", icon: IconAll, shortcut: "nav.alle", hint: "nav.allHint", compact: true },
      { to: "/backlog", label: "nav.backlog", icon: IconBacklog, shortcut: "nav.backlog", hint: "nav.backlogHint", under: "/" },
      { to: "/wiki", label: "nav.wiki", icon: IconWiki, shortcut: "nav.wiki", hint: "nav.wikiHint", compact: true },
      { to: "/pinnwand", label: "nav.pinboard", icon: IconPin, shortcut: "nav.pinnwand", hint: "nav.pinboardHint" },
      { to: "/zeit", label: "nav.time", icon: IconClock, shortcut: "nav.zeit", hint: "nav.timeHint" },
    ],
  },
  {
    items: [
      { to: "/projekte", label: "nav.projects", icon: IconFolder, shortcut: "nav.projekte", hint: "nav.projectsHint", tree: true, compact: true },
    ],
  },
  {
    footer: true,
    items: [
      { to: "/team", label: "nav.team", icon: IconTeam, shortcut: "nav.team", hint: "nav.teamHint" },
      { to: "/agents", label: "nav.agents", icon: IconSpark, shortcut: "nav.agents", hint: "nav.agentsHint", under: "/team" },
      { to: "/verlauf", label: "nav.history", icon: IconHistory, shortcut: "nav.verlauf", hint: "nav.historyHint", under: "/team" },
      { to: "/ideen", label: "nav.ideas", icon: IconBulb, shortcut: "nav.ideen", hint: "nav.ideasHint", secondary: true },
      { to: "/asse", label: "nav.aces", icon: IconAsse, shortcut: "nav.asse", secondary: true },
      { to: "/schluessel", label: "nav.keys", icon: IconKey, hint: "nav.keysHint", secondary: true },
    ],
  },
];
export const allNav = navGroups.flatMap((group) => group.items);

/** Whether the rail shows this place itself (not through the place it is under). */
export const inRail = (item: NavItem) => !item.under && !item.secondary;

/** The place the rail lights for `path`: its own entry or the one it is under. */
export function railPlace(path: string): NavItem["to"] | undefined {
  const matches = (to: string) =>
    to === "/" ? path === "/" : path === to || path.startsWith(`${to}/`);
  const item = allNav.find((entry) => matches(entry.to));
  return item?.under ?? item?.to;
}
