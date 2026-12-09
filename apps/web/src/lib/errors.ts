import type { ErrorCode } from "@zack/core";
import { type Language, translator } from "@zack/i18n";
import type { PlainKey } from "../i18n";

/**
 * The web client's half of error handling. The server answers in English for
 * agents (API, MCP, CLI); people read their own language. Known messages get
 * a sentence that says what to do next, everything else falls back by error
 * code, so no English or technical text reaches a person. The sentences live
 * in `packages/i18n/messages/errors.json`.
 *
 * `language` is German when left out, so callers that were written before
 * the app had two languages keep their wording; `errorText` in `lib/api.ts`
 * passes the language the page was rendered in.
 */
type Known = [
  RegExp,
  (
    | PlainKey
    | ((match: RegExpExecArray, t: ReturnType<typeof translator>) => string)
  ),
];

// These messages also cover responses from older servers during an upgrade.
const known: Known[] = [
  [/^No connection to the server[.!]?$/, "errors.offline"],
  [/^The server's answer could not be read[.!]?$/, "errors.unreadable"],
  [
    /^(This email address is not allowed|Diese E-Mail-Adresse ist nicht zugelassen)[.!]?$/,
    "errors.loginNotAllowed",
  ],
  [/^Only sign-in codes are available[.!]?$/, "errors.loginCodesOnly"],
  [
    /^(Email sending is not set up|E-Mail-Versand ist nicht eingerichtet)[.!]?$/,
    "errors.mailNotSetUp",
  ],
  [
    /^(The sign-in code could not be sent|Anmeldecode konnte nicht gesendet werden)[.!]?$/,
    "errors.codeNotSent",
  ],
  [
    /^(The email could not be sent|Die E-Mail konnte nicht gesendet werden)[.!]?$/,
    "errors.mailNotSent",
  ],
  [
    /Too big: expected string to have <=(\d+) characters/,
    (m, t) => t("errors.tooLongLimit", { limit: m[1] }),
  ],
  [/ist in diesem Workspace ausgeschaltet\./, "errors.areaDisabled"],
  // Keys: what a person meets on the Schlüssel page and the Inbox card.
  [/^Key changes cannot be undone from history/, "errors.keyUndo"],
  [
    /^([A-Z][A-Z0-9_]*) already exists in bundle (\S+?)\./,
    (m, t) =>
      t("errors.keyExists", {
        name: m[1],
        bundle: /^personal-[0-9a-f-]{36}$/.test(m[2])
          ? t("errors.ownKeys")
          : m[2],
      }),
  ],
  [
    /^(\S+) already holds ([A-Z][A-Z0-9_]*)\./,
    (m, t) => t("errors.keyHeld", { bundle: m[1], name: m[2] }),
  ],
  [
    /^You have no access to ([A-Z][A-Z0-9_]*)\. Ask @(\S+?) /,
    (m, t) => t("errors.keyAccess", { name: m[1], handle: m[2] }),
  ],
  [
    /^Bundle (\S+) not found/,
    (m, t) => t("errors.keyBundleGone", { bundle: m[1] }),
  ],
  [/^Key name: This name is reserved/, "errors.keyReserved"],
  [/^Key name:/, "errors.keyName"],
  [
    /^(Supply a value of 1 to 8192|Limit a value to 8192)/,
    "errors.keyValueLimit",
  ],
  [/^A bundle holds up to 100 names/, "errors.keyBundleLimit"],
  [/^Too many key access attempts/, "errors.keyRateLimit"],
  [/^Only the (human )?bundle owner/, "errors.keyBundleOwner"],
  [/^Use HTTPS for private key transfers/, "errors.keyHttps"],
  [/^Erase a removed key with key\.erase first/, "errors.keyErase"],
  [
    /^Too many prose (paragraphs|sentences): (\d+) \(limit (\d+)\)/,
    (m, t) =>
      t(
        m[1] === "paragraphs"
          ? "errors.tooMuchProseParagraphs"
          : "errors.tooMuchProseSentences",
        { count: m[2], limit: m[3] },
      ),
  ],
  [
    /^Project slug "[^"]+" belongs to the archived project "(.+)"\./,
    (m, t) => t("errors.projectArchived", { name: m[1] }),
  ],
  [
    /^Project slug "[^"]+" is already used by "(.+)"\./,
    (m, t) => t("errors.projectNameTaken", { name: m[1] }),
  ],
  [/^A record already uses that identifier/, "errors.identifierTaken"],
  [/^Other records depend on this change/, "errors.dependents"],
  [/^This address was removed from the workspace/, "errors.addressRemoved"],
  [
    /^@(\S+) already uses Zack/,
    (m, t) => t("errors.alreadyUsesZack", { handle: m[1] }),
  ],
  [/^This address is already invited/, "errors.alreadyInvited"],
  [
    /^@(\S+) has already signed in/,
    (m, t) => t("errors.alreadySignedIn", { handle: m[1] }),
  ],
  [/^The invitation mail could not be sent/, "errors.inviteFailed"],
  [/^Zack cannot send mail here/, "errors.inviteMailSetup"],
  [/^Only a product can have a focus/, "errors.focusProductsOnly"],
  [/^Only product projects have a side/, "errors.sideProductsOnly"],
  [/^Projects can nest one level/, "errors.nestOneLevel"],
  [/^Move the subprojects before nesting/, "errors.moveSubprojects"],
  [/^The document changed since it was read/, "errors.pageChanged"],
  [/^Move child documents/, "errors.moveSubpages"],
  [/^A document cannot be (moved|placed)/, "errors.pageUnderItself"],
  [/^Hard tasks require a human assignee/, "errors.hardNeedsHuman"],
  [/^Only trashed tasks can be restored/, "errors.notInTrash"],
  [/^Only humans can restore/, "errors.restoreHumansOnly"],
  [
    /^Only a draft or task in review can be approved/,
    "errors.notAwaitingApproval",
  ],
  [
    /^Only drafts and tasks in review can be rejected/,
    "errors.notAwaitingApprovalReject",
  ],
  [/^Use task\.approve/, "errors.useApproval"],
  [/^Reopen the task before changing its weight/, "errors.reopenBeforeBig"],
  [/^Only the workspace owner can lower the weight/, "errors.ownerLowersBig"],
  [/^Only the assignee may answer/, "errors.assigneeAnswers"],
  [/^Only the current assignee may decline/, "errors.assigneeDeclines"],
  [/^Choose one of the task's answer options/, "errors.chooseAnswer"],
  [/^Another actor holds this task/, "errors.taskTaken"],
  [/^Claim a task in todo, backlog or doing/, "errors.cannotClaim"],
  [
    /^Only backlog tasks without a due date can be extended/,
    "errors.extendBacklogOnly",
  ],
  [/^Restore the task before applying/, "errors.restoreFirst"],
  [/^This suggestion has already been resolved/, "errors.suggestionResolved"],
  [/^The suggested fields changed/, "errors.suggestionStale"],
  [/^This event has already been reverted/, "errors.alreadyReverted"],
  [/^This record changed after the event/, "errors.changedSince"],
  [/^Agents may only revert/, "errors.agentsRevertAgents"],
  [/^Source processing cannot be reverted/, "errors.sourceNotRevertible"],
  [/^Link two different tasks/, "errors.linkSelf"],
  [/^The task belongs to another project/, "errors.otherProject"],
  [/^A timeline entry needs a project/, "errors.timelineNeedsProject"],
  [/^Remove emoji from the title/, "errors.noEmoji"],
  [/^Too many bullets/, "errors.tooManyBullets"],
  [/^Too much prose/, "errors.tooMuchProse"],
  [/^Files must be 10 MB or smaller/, "errors.fileTooLarge"],
  [/^Upload failed[.!]?$/, "errors.uploadFailed"],
  [/^Nothing left to undo[.!]?$/, "errors.nothingToUndo"],
  [/^Only the workspace owner can/, "errors.ownerOnly"],
  [/^The workspace owner cannot be disabled/, "errors.ownerNotDisabled"],
  [/^A human must perform this operation/, "errors.humansOnly"],
  [/^Web Push is disabled/, "errors.pushDisabled"],
  [/^This actor is disabled/, "errors.accountDisabled"],
  [/^Transcription is not configured/, "errors.transcriptionSetup"],
  [/^Transcription failed/, "errors.transcriptionFailed"],
  [/^Only your own recording/, "errors.ownRecording"],
  [/^Choose an audio file in WebM/, "errors.audioFormat"],
  [/^Answer options must be distinct/, "errors.distinctOptions"],
  [
    /^options(?:\.\d+)?:.*(?:too big|<=120|at most 120)/i,
    "errors.optionLength",
  ],
  [/^title: Too small/, "errors.missingTitle"],
  [/^Choose a valid IANA time zone/, "errors.timeZone"],
  [
    /^(Task|Project|Document|Actor|Comment|Agent|Token|Source|File|Event)[\w ]* not found/,
    "errors.gone",
  ],
  // What the person saw is what gets billed or booked: say what to look at again.
  [
    /^The open time for (.+) changed after you looked at the draft/,
    (m, t) => t("errors.invoiceChanged", { client: m[1] }),
  ],
  [/^These entries changed after you looked at them/, "errors.timeChanged"],
  [
    /^Time is already tracked in this interval, so the suggestion/,
    "errors.timeOverlap",
  ],
];

const fieldKey: Record<string, PlainKey> = {
  Title: "errors.fieldTitle",
  Body: "errors.fieldBody",
  Comment: "errors.fieldComment",
  "Timeline title": "errors.fieldTimelineTitle",
  "Timeline body": "errors.fieldTimelineBody",
  Status: "errors.fieldStatus",
  Document: "errors.fieldDocument",
  "Document title": "errors.fieldDocumentTitle",
  "Idea title": "errors.fieldIdeaTitle",
  "Idea summary": "errors.fieldIdeaSummary",
  "Idea notes": "errors.fieldIdeaNotes",
};

const byCode: Record<ErrorCode, PlainKey> = {
  unauthorized: "errors.codeUnauthorized",
  forbidden: "errors.codeForbidden",
  area_disabled: "errors.areaDisabled",
  not_found: "errors.gone",
  conflict: "errors.codeConflict",
  validation: "errors.codeValidation",
  internal: "errors.codeInternal",
};

/*
 * Messages the server or the client already writes in German pass through.
 * Decided by words, not letters: an English sentence that quotes a German
 * name ("Project slug „mueller“ is used by „Müller“") is still English.
 */
const germanWords =
  /(^|[\s„(])(der|die|das|dem|den|des|ist|sind|nicht|kein|keine|nur|bitte|du|dich|dir|dein|deine|wähle|diese|dieser|dieses|schon|gibt|noch|mit|und|oder|zu|im|ein|eine|einen|kann|darf|wurde|für|über|höchstens)(?=$|[\s.,:;!?)“])/i;
const englishWords =
  /\b(the|is|are|was|were|not|cannot|can't|must|only|already|use|uses|with|this|that|these|to|of|for|be|has|have|please|choose|failed|invalid|required|too)\b/i;
const german = {
  test: (message: string) =>
    germanWords.test(message) && !englishWords.test(message),
};

/** Text for any error, by message where it is known, else by code. */
export function translateError(
  code: ErrorCode,
  message: string,
  hint?: string,
  language: Language = "de",
) {
  const t = translator(language);
  const long =
    /^(?:(Title|Body|Comment|Timeline title|Timeline body|Status|Document|Document title|Idea title|Idea summary|Idea notes) is too long|Too long): (\d+)\/(\d+)/.exec(
      message,
    );
  if (long) {
    const field = fieldKey[long[1]];
    const count = Number(long[2]);
    const limit = Number(long[3]);
    const over = count - limit;
    const subject = field
      ? t("errors.tooLongField", { field: t(field) })
      : t("errors.tooLongSubject");
    const params = { subject, count, limit };
    if (hint?.startsWith("Rewrite")) return t("errors.tooLongRewrite", params);
    return over > 0
      ? t("errors.tooLongOver", { ...params, over })
      : t("errors.tooLongCount", params);
  }
  if (code === "area_disabled" && language === "de" && german.test(message))
    return message;
  return (
    knownError(message, t) ??
    (language === "de" && german.test(message)
      ? message
      : t(byCode[code] ?? byCode.internal))
  );
}

function knownError(message: string, t: ReturnType<typeof translator>) {
  for (const [pattern, text] of known) {
    const match = pattern.exec(message);
    if (match) return typeof text === "string" ? t(text) : text(match, t);
  }
}

const authErrorKey = new Map<string, PlainKey>([
  ["ZACK_LOGIN_NOT_ALLOWED", "errors.loginNotAllowed"],
  ["ZACK_LOGIN_CODES_ONLY", "errors.loginCodesOnly"],
  ["ZACK_MAIL_NOT_CONFIGURED", "errors.mailNotSetUp"],
  ["ZACK_MAIL_DELIVERY_FAILED", "errors.mailNotSent"],
]);

/** Text for a Better Auth failure on the login page. */
export function loginErrorText(
  error: { status?: number; code?: string; message?: string },
  fallback: string,
  language: Language = "de",
) {
  const t = translator(language);
  const key = error.code && authErrorKey.get(error.code);
  if (key) return t(key);
  if (error.status === 429) return t("errors.tooManyAttempts");
  if (error.message) {
    const known = knownError(error.message, t);
    if (known) return known;
    if (language === "de" && german.test(error.message)) return error.message;
  }
  if (error.status === 400) return t("errors.checkEmail");
  return fallback;
}
