import type { ComponentType } from "react";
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
import { terms } from "./terms";

export type NavItem = {
  to: keyof FileRoutesByTo;
  label: string;
  icon: ComponentType<{ size?: number; className?: string }>;
  shortcut?: ShortcutId;
  /** One line for the tooltip: what this place is for. */
  hint?: string;
  /** The project tree hangs under this entry in the rail. */
  tree?: true;
};

export type NavGroup = { label?: string; items: NavItem[] };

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
      { to: "/", label: "Heute", icon: IconToday, shortcut: "nav.heute", hint: terms.heute },
      { to: "/inbox", label: "Inbox", icon: IconInbox, shortcut: "nav.inbox", hint: terms.inbox },
      { to: "/pinnwand", label: "Pinnwand", icon: IconPin, shortcut: "nav.pinnwand", hint: terms.pinnwand },
      { to: "/backlog", label: "Backlog", icon: IconBacklog, shortcut: "nav.backlog", hint: terms.backlog },
      { to: "/zeit", label: "Zeit", icon: IconClock, shortcut: "nav.zeit", hint: terms.zeit },
    ],
  },
  {
    label: "Überblick",
    items: [
      { to: "/projekte", label: "Projekte", icon: IconFolder, shortcut: "nav.projekte", hint: terms.projekte, tree: true },
      { to: "/ideen", label: "Ideen", icon: IconBulb, shortcut: "nav.ideen", hint: terms.ideen },
      { to: "/asse", label: "Asse", icon: IconAsse, shortcut: "nav.asse" },
      { to: "/alle", label: "Alle", icon: IconAll, shortcut: "nav.alle", hint: terms.alle },
      { to: "/team", label: "Team", icon: IconTeam, shortcut: "nav.team", hint: terms.team },
    ],
  },
  {
    label: "Wissen und Agents",
    items: [
      { to: "/wiki", label: "Wiki", icon: IconWiki, shortcut: "nav.wiki", hint: terms.wiki },
      { to: "/verlauf", label: "Verlauf", icon: IconHistory, shortcut: "nav.verlauf", hint: terms.verlauf },
      { to: "/agents", label: "Agents", icon: IconSpark, shortcut: "nav.agents", hint: terms.agents },
      { to: "/schluessel", label: "Schlüssel", icon: IconKey, hint: terms.schluessel },
    ],
  },
];
export const allNav = navGroups.flatMap((group) => group.items);
