import type { ErrorCode } from "@zack/core";

/**
 * The web client's half of error handling. The server answers in English for
 * agents (API, MCP, CLI); people read German. Known messages get a sentence
 * that says what to do next, everything else falls back by error code, so no
 * English or technical text reaches a person.
 */
type Known = [RegExp, string | ((match: RegExpExecArray) => string)];

const known: Known[] = [
  [
    /Too big: expected string to have <=(\d+) characters/,
    (m) => `Zu lang: höchstens ${m[1]} Zeichen. Bitte kürzen.`,
  ],
  [
    /ist in diesem Workspace ausgeschaltet\./,
    (match) => match.input ?? match[0],
  ],
  // Keys: what a person meets on the Schlüssel page and the Inbox card.
  [
    /^Key changes cannot be undone from history/,
    "Schlüsselaktionen lassen sich im Verlauf nicht zurücknehmen. Ändere den Schlüssel auf der Seite Schlüssel.",
  ],
  [
    /^([A-Z][A-Z0-9_]*) already exists in bundle (\S+?)\./,
    (m) =>
      `${m[1]} gibt es schon in ${/^personal-[0-9a-f-]{36}$/.test(m[2]) ? "deinen eigenen Schlüsseln" : m[2]}.`,
  ],
  [
    /^(\S+) already holds ([A-Z][A-Z0-9_]*)\./,
    (m) => `In ${m[1]} liegt schon ein ${m[2]}.`,
  ],
  [
    /^You have no access to ([A-Z][A-Z0-9_]*)\. Ask @(\S+?) /,
    (m) => `Du hast keinen Zugriff auf ${m[1]}. Frag @${m[2]}.`,
  ],
  [
    /^Bundle (\S+) not found/,
    (m) => `Die Sammlung ${m[1]} gibt es nicht mehr.`,
  ],
  [
    /^Key name: This name is reserved/,
    "Diesen Namen braucht das System (wie PATH oder ZACK_…). Nimm einen anderen.",
  ],
  [
    /^Key name:/,
    "Der Name braucht Großbuchstaben, Ziffern oder _, zum Beispiel SPEECH_KEY.",
  ],
  [
    /^(Supply a value of 1 to 8192|Limit a value to 8192)/,
    "Ein Wert darf höchstens 8192 Bytes lang sein.",
  ],
  [
    /^A bundle holds up to 100 names/,
    "Eine Sammlung fasst höchstens 100 Schlüssel.",
  ],
  [
    /^Too many key access attempts/,
    "Zu viele Abrufe in kurzer Zeit. Warte eine Minute.",
  ],
  [
    /^Only the (human )?bundle owner/,
    "Das kann nur die Person, der die Sammlung gehört.",
  ],
  [
    /^Use HTTPS for private key transfers/,
    "Schlüsselwerte gehen nur über HTTPS.",
  ],
  [
    /^Erase a removed key with key\.erase first/,
    "Lösch den Schlüssel zuerst, dann kannst du ihn aus der Sammlung nehmen.",
  ],
  [
    /^Too many prose (paragraphs|sentences): (\d+) \(limit (\d+)\)/,
    (m) =>
      `Zu viel Fließtext: ${m[2]}/${m[3]} ${m[1] === "paragraphs" ? "Absätze" : "Sätze"}. Als Stichpunkte schreiben.`,
  ],
  [
    /^Project slug "[^"]+" belongs to the archived project "(.+)"\./,
    (m) =>
      `„${m[1]}“ liegt im Archiv. Unter Projekte → Archiv holst du es zurück.`,
  ],
  [
    /^Project slug "[^"]+" is already used by "(.+)"\./,
    (m) => `„${m[1]}“ gibt es schon. Wähl einen anderen Namen.`,
  ],
  [
    /^A record already uses that identifier/,
    "Das gibt es schon. Nimm einen anderen Namen oder ein anderes Kürzel.",
  ],
  [
    /^Other records depend on this change/,
    "Daran hängt noch etwas anderes. Räum das zuerst auf.",
  ],
  [
    /^This address was removed from the workspace/,
    "Diese Adresse wurde entfernt. Hol die Person zuerst im Verlauf zurück.",
  ],
  [/^@(\S+) already uses Zack/, (m) => `@${m[1]} nutzt Zack schon.`],
  [
    /^This address is already invited/,
    "Diese Adresse ist schon eingeladen. Sende die Einladung erneut.",
  ],
  [
    /^@(\S+) has already signed in/,
    (m) => `@${m[1]} hat sich schon angemeldet.`,
  ],
  [
    /^The invitation mail could not be sent/,
    "Die Einladung ließ sich nicht senden. Es wurde nichts gespeichert, versuch es noch mal.",
  ],
  [
    /^Zack cannot send mail here/,
    "Hier ist kein E-Mail-Versand eingerichtet (RESEND_API_KEY, RESEND_FROM).",
  ],
  [/^Only a product can have a focus/, "Einen Fokus haben nur Produkte."],
  [
    /^Only product projects have a side/,
    "Sales und Produkt gibt es nur bei Produkten.",
  ],
  [
    /^Projects can nest one level/,
    "Projekte lassen sich nur eine Ebene tief einordnen.",
  ],
  [
    /^Move the subprojects before nesting/,
    "Dieses Projekt hat Unterprojekte. Verschieb die zuerst, dann kannst du es einordnen.",
  ],
  [
    /^The document changed since it was read/,
    "Die Seite wurde inzwischen geändert. Lade sie neu und trag deine Änderung noch mal ein.",
  ],
  [
    /^Move child documents/,
    "Erst die Unterseiten verschieben, dann das Projekt wechseln.",
  ],
  [
    /^A document cannot be (moved|placed)/,
    "Eine Seite kann nicht unter sich selbst liegen.",
  ],
  [
    /^Hard tasks require a human assignee/,
    "Schwere Aufgaben macht ein Mensch. Weise sie einer Person zu.",
  ],
  [
    /^Only trashed tasks can be restored/,
    "Die Aufgabe liegt nicht mehr im Papierkorb.",
  ],
  [
    /^Only humans can restore/,
    "Nur Menschen holen Aufgaben aus dem Papierkorb.",
  ],
  [
    /^Only a draft or task in review can be approved/,
    "Die Aufgabe wartet nicht mehr auf Freigabe.",
  ],
  [
    /^Only drafts and tasks in review can be rejected/,
    "Die Aufgabe wartet nicht mehr auf Freigabe.",
  ],
  [
    /^Use task\.approve/,
    "Die Aufgabe wartet auf Freigabe. Gib sie frei oder lehne sie ab.",
  ],
  [
    /^Reopen the task before changing its weight/,
    "Öffne die Aufgabe wieder, bevor du sie auf groß setzt.",
  ],
  [
    /^Only the workspace owner can lower the weight/,
    "Nur der Inhaber kann eine große Aufgabe kleiner machen.",
  ],
  [/^Only the assignee may answer/, "Antworten kann nur, wer die Aufgabe hat."],
  [
    /^Only the current assignee may decline/,
    "Zurückgeben kann nur, wer die Aufgabe hat.",
  ],
  [/^Choose one of the task's answer options/, "Wähl eine der Antworten."],
  [
    /^Another actor holds this task/,
    "Die Aufgabe hat schon jemand anderes genommen.",
  ],
  [
    /^Claim a task in todo, backlog or doing/,
    "Diese Aufgabe kann man gerade nicht nehmen.",
  ],
  [
    /^Only backlog tasks without a due date can be extended/,
    "Verlängern geht nur im Backlog und ohne Termin.",
  ],
  [
    /^Restore the task before applying/,
    "Hol die Aufgabe erst aus dem Papierkorb.",
  ],
  [
    /^This suggestion has already been resolved/,
    "Der Vorschlag ist schon erledigt.",
  ],
  [
    /^The suggested fields changed/,
    "Die Aufgabe wurde inzwischen geändert. Der Vorschlag passt nicht mehr.",
  ],
  [
    /^This event has already been reverted/,
    "Das ist schon rückgängig gemacht.",
  ],
  [
    /^This record changed after the event/,
    "Das wurde danach noch einmal geändert. Mach zuerst die neueren Änderungen rückgängig.",
  ],
  [
    /^Agents may only revert/,
    "Agents dürfen nur Änderungen von Agents rückgängig machen.",
  ],
  [
    /^Source processing cannot be reverted/,
    "Eine Auswertung lässt sich nicht rückgängig machen. Lehne die Entwürfe einzeln ab.",
  ],
  [
    /^Link two different tasks/,
    "Eine Aufgabe kann nicht mit sich selbst verknüpft werden.",
  ],
  [
    /^The task belongs to another project/,
    "Die Aufgabe gehört zu einem anderen Projekt.",
  ],
  [
    /^A timeline entry needs a project/,
    "Ein Eintrag im Verlauf braucht ein Projekt.",
  ],
  [/^Remove emoji from the title/, "Bitte keine Emoji im Titel."],
  [/^Too many bullets/, "Zu viele Stichpunkte. Behalte die fünf wichtigsten."],
  [
    /^Too much prose/,
    "Zu viel Fließtext. Als höchstens 4 Stichpunkte schreiben.",
  ],
  [
    /^Files must be 10 MB or smaller/,
    "Dateien dürfen höchstens 10 MB groß sein.",
  ],
  [/^Only the workspace owner can/, "Das kann nur der Inhaber des Workspaces."],
  [
    /^The workspace owner cannot be disabled/,
    "Der Inhaber kann nicht deaktiviert werden.",
  ],
  [/^A human must perform this operation/, "Das kann nur ein Mensch."],
  [
    /^Web Push is disabled/,
    "Benachrichtigungen sind auf diesem Server nicht eingerichtet.",
  ],
  [/^This actor is disabled/, "Dein Zugang ist deaktiviert. Frag den Inhaber."],
  [
    /^Transcription is not configured/,
    "Diktieren ist hier noch nicht eingerichtet. Der Inhaber hinterlegt dafür einen Schlüssel für die Transkription.",
  ],
  [/^Transcription failed/, "Nicht verstanden. Sprich es noch mal ein."],
  [
    /^Only your own recording/,
    "Nur deine eigenen Aufnahmen lassen sich abschreiben.",
  ],
  [
    /^Choose an audio file in WebM/,
    "Das ist keine Audiodatei, die Zack lesen kann (WebM, MP4, M4A, MP3, WAV, Ogg oder FLAC).",
  ],
  [
    /^Answer options must be distinct/,
    "Antwortoptionen müssen unterschiedlich sein.",
  ],
  [
    /^options(?:\.\d+)?:.*(?:too big|<=120|at most 120)/i,
    "Eine Antwortoption ist zu lang (höchstens 120 Zeichen).",
  ],
  [/^title: Too small/, "Gib zuerst einen Titel ein."],
  [
    /^Choose a valid IANA time zone/,
    "Unbekannte Zeitzone. Verwende z. B. Europe/Berlin.",
  ],
  [
    /^(Task|Project|Document|Actor|Comment|Agent|Token|Source|File|Event)[\w ]* not found/,
    "Das gibt es nicht mehr. Vielleicht wurde es gerade gelöscht oder archiviert.",
  ],
  // What the person saw is what gets billed or booked: say what to look at again.
  [
    /^The open time for (.+) changed after you looked at the draft/,
    (m) =>
      `Für ${m[1]} ist seitdem Zeit dazugekommen oder hat sich geändert. Sieh dir die Rechnung noch mal an.`,
  ],
  [
    /^These entries changed after you looked at them/,
    "Die Leistungen haben sich geändert, seit du sie angesehen hast. Sieh dir die Beträge noch mal an.",
  ],
  [
    /^Time is already tracked in this interval, so the suggestion/,
    "In dieser Zeit ist schon etwas erfasst.",
  ],
];

const germanField: Record<string, string> = {
  Title: "Titel",
  Body: "Details",
  Comment: "Kommentar",
  "Timeline title": "Titel",
  "Timeline body": "Beschreibung",
  Status: "Stand",
  Document: "Dokument",
  "Document title": "Dokumenttitel",
  "Idea title": "Ideentitel",
  "Idea summary": "Kurzbeschreibung",
  "Idea notes": "Notizen",
};

const byCode: Record<ErrorCode, string> = {
  unauthorized: "Bitte neu anmelden.",
  forbidden: "Das darfst du hier nicht.",
  area_disabled: "Dieser Bereich ist in diesem Workspace ausgeschaltet.",
  not_found:
    "Das gibt es nicht mehr. Vielleicht wurde es gerade gelöscht oder archiviert.",
  conflict: "Das hat sich gerade geändert. Lade neu und versuch es noch mal.",
  validation: "Das passt so nicht. Prüf deine Eingabe.",
  internal: "Etwas ist schiefgelaufen. Versuch es gleich noch mal.",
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

/** German text for any error, by message where it is known, else by code. */
export function translateError(
  code: ErrorCode,
  message: string,
  hint?: string,
) {
  const long =
    /^(?:(Title|Body|Comment|Timeline title|Timeline body|Status|Document|Document title|Idea title|Idea summary|Idea notes) is too long|Too long): (\d+)\/(\d+)/.exec(
      message,
    );
  if (long) {
    const fieldName = long[1] ? germanField[long[1]] : null;
    const count = Number(long[2]);
    const cap = Number(long[3]);
    const over = count - cap;
    const subject = fieldName ? `${fieldName} zu lang` : "Zu lang";
    if (hint?.startsWith("Rewrite"))
      return `${subject}: ${count}/${cap} Zeichen. Als höchstens 4 Stichpunkte schreiben.`;
    return over > 0
      ? `${subject}: ${count}/${cap} Zeichen. Kürze um ${over} Zeichen.`
      : `${subject}: ${count}/${cap} Zeichen. Bitte kürzen.`;
  }
  for (const [pattern, text] of known) {
    const match = pattern.exec(message);
    if (match) return typeof text === "string" ? text : text(match);
  }
  if (german.test(message)) return message;
  return byCode[code] ?? byCode.internal;
}

/** German text for a Better Auth failure on the login page. */
export function loginErrorText(
  error: { status?: number; message?: string },
  fallback: string,
) {
  if (error.status === 429)
    return "Zu viele Versuche. Warte eine Minute und versuch es dann noch mal.";
  if (error.message && german.test(error.message)) return error.message;
  if (error.status === 400) return "Prüf die E-Mail-Adresse.";
  return fallback;
}
