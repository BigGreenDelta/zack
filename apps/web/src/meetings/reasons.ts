import { type Language, t } from "@zack/i18n";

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
] as const;

/** Older meetings store the German reason returned by the AI service. */
export function meetingReason(
  reason: unknown,
  language: Language,
  fallback:
    | "webMeetings.dieKiIstGerade"
    | "webMeetings.connectionProblem" = "webMeetings.dieKiIstGerade",
) {
  const match = reasons.find((key) => t("de", key) === reason);
  if (match) return t(language, match);
  if (language === "de" && typeof reason === "string") return reason;
  const googleStatus =
    typeof reason === "string"
      ? /^Google antwortet mit Fehler (\d+)\./.exec(reason)?.[1]
      : undefined;
  return googleStatus
    ? t(language, "webMeetings.googleError", { status: googleStatus })
    : t(language, fallback);
}
