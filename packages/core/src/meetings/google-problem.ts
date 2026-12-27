import { type Language, languages, t } from "@zack/i18n";

/** `meta.kind` of the notice that Google Meet needs to be connected again. */
export const googleMeetNotice = "google_meet";

const googleProblemKeys = [
  "serverErrors.googleDelegation",
  "serverErrors.googleInvalidGrant",
  "serverErrors.googleForbidden",
  "serverErrors.googleRateLimited",
  "serverErrors.googleUnreachable",
] as const;

/** Localizes a persisted Google Meet problem string into the reader's language. */
export function translateGoogleProblem(
  message: string | null | undefined,
  language: Language,
): string | null {
  if (!message) return null;
  for (const key of googleProblemKeys) {
    if (languages.some((stored) => message === t(stored, key)))
      return t(language, key);
  }
  const status = Number(/\d+/.exec(message)?.[0]);
  const byStatus = (stored: Language) =>
    t(stored, "serverErrors.googleStatus", { status });
  if (languages.some((stored) => message === byStatus(stored)))
    return byStatus(language);
  return message;
}
