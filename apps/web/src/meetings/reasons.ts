import { type Language, t } from "@zack/i18n";

const aiReasons = [
  "webMeetings.aiBudget",
  "webMeetings.aiNoKey",
  "webMeetings.aiInvalidKey",
  "webMeetings.aiNoCredit",
  "webMeetings.aiOutage",
  "webMeetings.aiNoModel",
  "webMeetings.aiRefused",
  "webMeetings.aiInvalidOutput",
  "webMeetings.aiFailed",
] as const;

/** Older meetings store the German reason returned by the AI service. */
export function meetingReason(reason: unknown, language: Language) {
  const match = aiReasons.find((key) => t("de", key) === reason);
  if (match) return t(language, match);
  if (language === "de" && typeof reason === "string") return reason;
  return t(language, "webMeetings.dieKiIstGerade");
}
