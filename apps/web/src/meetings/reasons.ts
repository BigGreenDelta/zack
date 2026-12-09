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

function localizeAutoNotesPath(raw: string, language: Language): string {
  for (const key of [
    "serverErrors.meetingAutoNotesGoogle",
    "serverErrors.meetingAutoNotesSlack",
  ] as const) {
    if (languages.some((lang) => t(lang, key) === raw)) return t(language, key);
  }
  return raw;
}

function localizeHealthSentence(
  reason: string,
  language: Language,
): string | null {
  const empty =
    /^(?:(\d+) meetings? without transcript and notes: |(\d+) Meetings ohne Transkript und Notizen: )(.+)$/.exec(
      reason,
    );
  if (empty) {
    return t(language, "serverErrors.meetingHealthEmpty", {
      count: Number(empty[1] ?? empty[2]),
      path: localizeAutoNotesPath(empty[3], language),
    });
  }
  const none =
    /^(?:No meeting has arrived in (\d+) days? since connecting: |Seit (\d+) Tagen nach dem Verbinden kein Meeting angekommen: )(.+)$/.exec(
      reason,
    );
  if (none) {
    return t(language, "serverErrors.meetingHealthNoneSinceConnect", {
      days: Number(none[1] ?? none[2]),
      path: localizeAutoNotesPath(none[3], language),
    });
  }
  const quiet =
    /^(?:No meeting has arrived for (\d+) days?, usually (almost daily|every (\d+) days?): |Seit (\d+) Tagen kein Meeting angekommen, sonst (fast täglich|alle (\d+) Tage): )(.+)$/.exec(
      reason,
    );
  if (quiet) {
    const days = Number(quiet[1] ?? quiet[4]);
    const everyDays = quiet[3] ?? quiet[6];
    const rhythm = everyDays
      ? t(language, "serverErrors.meetingHealthEveryDays", {
          days: Number(everyDays),
        })
      : t(language, "serverErrors.meetingHealthDaily");
    return t(language, "serverErrors.meetingHealthQuiet", {
      days,
      rhythm,
      path: localizeAutoNotesPath(quiet[7], language),
    });
  }
  return null;
}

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
  const health = localizeHealthSentence(reason, language);
  if (health) return health;
  const googleStatus =
    /^(?:Google antwortet mit Fehler|Google responded with error) (\d+)\./.exec(
      reason,
    )?.[1];
  if (googleStatus)
    return t(language, "webMeetings.googleError", { status: googleStatus });
  if (language === "de") return reason;
  return t(language, fallback);
}
