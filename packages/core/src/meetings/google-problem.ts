import { type Language, t } from "@zack/i18n";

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
    if (message === t("de", key) || message === t("en", key))
      return t(language, key);
  }
  const statusMatch =
    /^(?:Google antwortet mit Fehler|Google responded with error) (\d+)\./.exec(
      message,
    );
  if (statusMatch)
    return t(language, "serverErrors.googleStatus", {
      status: Number(statusMatch[1]),
    });
  return message;
}
