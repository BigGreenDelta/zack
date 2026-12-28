import type { Translate } from "../i18n";

/** The final sentence of the localized error fits on a phone card. */
export function suggestionConflict(t: Translate) {
  return t("errors.suggestionStale").split(". ").at(-1);
}
