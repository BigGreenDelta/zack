import { useQuery } from "@tanstack/react-query";
import { type Area, areaIds } from "@zack/core/area-definitions";
import { connectionName } from "@zack/core/connection-name";
import { useMemo } from "react";
import { signInHash } from "../agents/sign-in-links";
import {
  type Language,
  type PlainKey,
  type Translate,
  useLanguage,
  useT,
} from "../i18n";
import { scorePaletteItem } from "../keyboard/palette-rank";
import { opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import {
  memberSections,
  ownerSections,
  type SettingsSection,
} from "./section-ids";

/** Name of each section, and what it holds where its content does not say so. */
export const sectionText: Record<
  SettingsSection,
  { title: PlainKey; hint?: PlainKey }
> = {
  profile: { title: "settingsWindow.profile" },
  language: { title: "settings.language" },
  notifications: { title: "settingsWindow.notifications" },
  telegram: { title: "line.title" },
  device: {
    title: "settingsWindow.device",
    hint: "settingsWindow.deviceHint",
  },
  groups: { title: "groups.title", hint: "groups.hint" },
  areas: { title: "settings.areas" },
  "agent-rules": { title: "agentRules.title" },
  "telegram-bot": { title: "line.bot" },
  "background-ai": {
    title: "webAgents.backgroundAi",
    hint: "webAgents.backgroundAiHelp",
  },
  meetings: { title: "settings.meetings", hint: "settings.meetingsHint" },
  tasks: { title: "nav.tasks" },
};

type Setting = {
  id: string;
  section: SettingsSection;
  title: PlainKey;
  hint?: PlainKey;
  /** Everyday words for it, separated by commas. */
  words?: PlainKey;
  /** Only the workspace owner has it, in a section everyone has. */
  owner?: true;
};

const areaWords: Partial<Record<Area, PlainKey>> = {
  time: "settingsWindow.wordsTime",
  runner: "settingsWindow.wordsRunner",
  keys: "settingsWindow.wordsKeys",
};

/**
 * Every setting the search finds, besides the areas. The title is also the text by which the
 * window points the setting out, so take the words that stand on the screen.
 */
const allSettings: Setting[] = [
  {
    id: "name",
    section: "profile",
    title: "settings.name",
    words: "settingsWindow.wordsName",
  },
  {
    id: "handle",
    section: "profile",
    title: "settings.handle",
    hint: "settings.handleHint",
    words: "settingsWindow.wordsHandle",
  },
  {
    id: "sign-in",
    section: "profile",
    title: "settingsWindow.signIn",
    hint: "settingsWindow.signInHint",
    words: "settingsWindow.wordsSignIn",
  },
  {
    id: "sign-out",
    section: "profile",
    title: "settings.signOut",
    words: "settingsWindow.wordsSignOut",
  },
  {
    id: "version",
    section: "profile",
    title: "settings.versionCopy",
    words: "settingsWindow.wordsVersion",
  },
  {
    id: "language",
    section: "language",
    title: "settings.language",
    hint: "settings.languageHint",
    words: "settingsWindow.wordsLanguage",
  },
  {
    id: "workspace-language",
    section: "language",
    title: "settings.workspaceLanguage",
    hint: "settings.workspaceLanguageHint",
    words: "settingsWindow.wordsWorkspaceLanguage",
    owner: true,
  },
  {
    id: "push",
    section: "notifications",
    title: "settings.notifications",
    words: "settingsWindow.wordsPush",
  },
  {
    id: "suggestions",
    section: "notifications",
    title: "pageReview.settingLabel",
    hint: "pageReview.settingHint",
    words: "settingsWindow.wordsSuggestions",
  },
  {
    id: "telegram",
    section: "telegram",
    title: "line.title",
    hint: "line.hint",
    words: "settingsWindow.wordsTelegram",
  },
  {
    id: "telegram-hours",
    section: "telegram",
    title: "line.from",
    words: "settingsWindow.wordsHours",
  },
  {
    id: "morning",
    section: "telegram",
    title: "line.morning",
    hint: "line.morningHint",
    words: "settingsWindow.wordsMorning",
  },
  {
    id: "look",
    section: "device",
    title: "view.title",
    words: "settingsWindow.wordsLook",
  },
  {
    id: "sounds",
    section: "device",
    title: "sounds.interface",
    hint: "sounds.interfaceHint",
    words: "settingsWindow.wordsSounds",
  },
  {
    id: "groups",
    section: "groups",
    title: "groups.title",
    hint: "groups.hint",
    words: "settingsWindow.wordsGroups",
  },
  {
    id: "groups-projects",
    section: "groups",
    title: "groups.tabProjects",
    words: "settingsWindow.wordsHidden",
  },
  {
    id: "groups-who",
    section: "groups",
    title: "groups.tabWho",
    words: "settingsWindow.wordsWho",
  },
  {
    id: "agent-rules",
    section: "agent-rules",
    title: "agentRules.title",
    hint: "agentRules.hint",
    words: "settingsWindow.wordsRules",
  },
  {
    id: "telegram-bot",
    section: "telegram-bot",
    title: "line.bot",
    words: "settingsWindow.wordsBot",
  },
  {
    id: "background-ai",
    section: "background-ai",
    title: "webAgents.backgroundAi",
    hint: "agentRules.budgetHint",
    words: "settingsWindow.wordsAi",
  },
  {
    id: "meetings",
    section: "meetings",
    title: "settings.meetings",
    hint: "settings.meetingsHint",
    words: "settingsWindow.wordsMeetings",
  },
  {
    id: "task-expiry",
    section: "tasks",
    title: "taskExpiry.title",
    hint: "taskExpiry.hint",
    words: "taskExpiry.words",
  },
];

export type FoundSetting = {
  id: string;
  section: SettingsSection | "agents";
  title: string;
  sectionTitle: string;
  keywords: string[];
};

const isOwners = (section: SettingsSection) =>
  (ownerSections as readonly string[]).includes(section);

/** The settings this person has, in their language. */
export function settingsFor(owner: boolean, t: Translate): FoundSetting[] {
  const areas = areaIds.map((area): FoundSetting => {
    const words = areaWords[area];
    return {
      id: `area-${area}`,
      section: "areas",
      title: t(`areas.${area}Name`),
      sectionTitle: t("settings.areas"),
      keywords: [
        ...(words ? t(words).split(", ") : []),
        t("settings.areas"),
        t(`areas.${area}Description`),
      ],
    };
  });
  const others = allSettings
    .filter((item) => owner || (!item.owner && !isOwners(item.section)))
    .map(({ id, section, title, hint, words }) => ({
      id,
      section,
      title: t(title),
      sectionTitle: t(sectionText[section].title),
      keywords: [
        ...(words ? t(words).split(", ") : []),
        t(sectionText[section].title),
        ...(hint ? [t(hint)] : []),
      ],
    }));
  return owner ? [...others, ...areas] : others;
}

/** The matching settings, best first, ranked as in the command palette. */
export function findSettings(settings: FoundSetting[], query: string) {
  return settings
    .map((item) => ({
      item,
      score: scorePaletteItem(
        {
          id: item.id,
          label: item.title,
          keywords: item.keywords,
          category: "result",
        },
        query,
      ),
    }))
    .filter(({ score }) => score > 0)
    .sort((a, b) => b.score - a.score)
    .map(({ item }) => item);
}

export function signInSettings(
  rows: {
    id: string;
    agent: string;
    agentName: string;
    client: string | null;
    signInName?: string | null;
    verifiedHost: string | null;
  }[],
  language: Language,
  t: Translate,
): FoundSetting[] {
  return rows.map((row) => ({
    id: signInHash(row.id),
    section: "agents",
    title:
      row.signInName ??
      (row.client
        ? connectionName(row.client, language)
        : (row.verifiedHost ?? row.agentName)),
    sectionTitle: `${t("webAgents.signIns")} · @${row.agent}`,
    keywords: [
      row.agent,
      row.agentName,
      row.id,
      t("nav.agents"),
      t("webAgents.signIns"),
      t("webAgents.disconnect"),
      t("agentsConnect.machineWakes"),
    ],
  }));
}

export function useSettings() {
  const t = useT();
  const me = useMe();
  const language = useLanguage();
  const { data } = useQuery(opQuery("connection.list", {}));
  const owner = me.kind === "human" && me.role === "owner";
  return useMemo(
    () => ({
      owner,
      sections: [...memberSections, ...(owner ? ownerSections : [])],
      settings: [
        ...settingsFor(owner, t),
        ...signInSettings(data ?? [], language, t),
      ],
    }),
    [owner, t, language, data],
  );
}
