import { type Language, languages, t } from "@zack/i18n";

const reasons = [
  "webMeetings.aiBudget",
  "webMeetings.aiNoKey",
  "webMeetings.aiInvalidKey",
  "webMeetings.aiNoCredit",
  "webMeetings.aiOutage",
  "webMeetings.aiNoModel",
  "webMeetings.aiRefused",
  "webMeetings.aiInvalidOutput",
  "webMeetings.aiFailed",
  "webMeetings.slackNotConfigured",
  "webMeetings.googleDelegation",
  "webMeetings.googleKey",
  "webMeetings.googleForbidden",
  "webMeetings.googleRateLimit",
  "webMeetings.googleUnavailable",
  "webMeetings.analysisFailed",
  "serverErrors.aiBudget",
  "serverErrors.aiNoKey",
  "serverErrors.aiInvalidKey",
  "serverErrors.aiNoCredit",
  "serverErrors.aiOutage",
  "serverErrors.aiNoModel",
  "serverErrors.aiRefused",
  "serverErrors.aiInvalidOutput",
  "serverErrors.aiFailed",
  "serverErrors.meetingSlackNotConfiguredShort",
  "serverErrors.googleDelegation",
  "serverErrors.googleInvalidGrant",
  "serverErrors.googleForbidden",
  "serverErrors.googleRateLimited",
  "serverErrors.googleUnreachable",
] as const;

/** Localizes server protocol / stored meeting reasons into the viewer's language. */
export function meetingReason(
  reason: unknown,
  language: Language,
  fallback:
    | "webMeetings.dieKiIstGerade"
    | "webMeetings.connectionProblem" = "webMeetings.dieKiIstGerade",
) {
  if (typeof reason !== "string") return t(language, fallback);
  const match = reasons.find((key) =>
    languages.some((lang) => t(lang, key) === reason),
  );
  if (match) return t(language, match);
  const googleStatus =
    /^(?:Google antwortet mit Fehler|Google responded with error) (\d+)\./.exec(
      reason,
    )?.[1];
  if (googleStatus)
    return t(language, "webMeetings.googleError", { status: googleStatus });
  if (language === "de") return reason;
  return t(language, fallback);
}
