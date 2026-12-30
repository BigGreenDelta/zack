/** The sections of the settings window; each is the value of `?settings=`. */
export const memberSections = [
  "profile",
  "language",
  "notifications",
  "telegram",
  "device",
] as const;
export const ownerSections = [
  "groups",
  "areas",
  "agent-rules",
  "telegram-bot",
  "background-ai",
  "meetings",
  "tasks",
] as const;

export type SettingsSection =
  | (typeof memberSections)[number]
  | (typeof ownerSections)[number];

const all: readonly string[] = [...memberSections, ...ownerSections];

/**
 * `true` opens the window without a section, as every link before them did,
 * and so does a section that does not exist.
 */
export function settingsSearch(
  value: unknown,
): true | SettingsSection | undefined {
  if (all.includes(value as string)) return value as SettingsSection;
  return value === true || (typeof value === "string" && value !== "")
    ? true
    : undefined;
}
