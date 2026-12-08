/**
 * Interface text for signing in by link, the welcome page and invitations.
 * German like the rest of the interface for now; kept in one place so it
 * converts in one step when the interface learns English.
 */
export const access = {
  login: {
    title: "Bei Zack anmelden",
    intro: "Wir schicken dir einen Link per E-Mail.",
    send: "Link senden",
    /** Said for every address, so the page never tells who may sign in. */
    sent: "Falls die Adresse freigeschaltet ist, kommt gleich ein Link. Oder gib den Code aus der Mail ein.",
    linkExpired:
      "Der Link ist abgelaufen oder wurde schon benutzt. Fordere einfach einen neuen an.",
    invitationExpired:
      "Deine Einladung ist abgelaufen. Melde dich einfach mit deiner Adresse an.",
    invitationUsed:
      "Dieser Einladungslink gilt nicht mehr. Melde dich mit deiner Adresse an.",
  },
  link: {
    title: "Hier klappt der Link nicht",
    body: "Er gilt fünf Minuten und nur in dem Browser, in dem du ihn angefordert hast. Gib dort den Code aus der Mail ein oder fordere hier einen neuen Link an.",
    action: "Hier anmelden",
    /** The asking browser: one more click, so no preview can use the link. */
    confirmTitle: "Bei Zack anmelden",
    confirmBody:
      "Noch ein Klick. So kann kein Vorschau-Programm den Link für dich verbrauchen.",
    confirmAction: "Anmelden",
  },
  /**
   * The page the invitation's button opens. It speaks the invitation's
   * language, so the mail and the first page a person sees agree.
   */
  welcome: {
    en: {
      title: "Welcome to Zack",
      body: (inviter: string) =>
        `${inviter} invited you. One click and you’re in.`,
      action: "Get started",
      expiredTitle: "This invitation has expired",
      expiredBody: "No problem: sign in with your address instead.",
      usedTitle: "This link no longer works",
      usedBody:
        "It was already used or sent again. Sign in with your address instead.",
      signIn: "Sign in",
    },
    de: {
      title: "Willkommen bei Zack",
      body: (inviter: string) =>
        `${inviter} hat dich eingeladen. Ein Klick und du bist drin.`,
      action: "Loslegen",
      expiredTitle: "Die Einladung ist abgelaufen",
      expiredBody: "Kein Problem: Melde dich einfach mit deiner Adresse an.",
      usedTitle: "Dieser Link gilt nicht mehr",
      usedBody:
        "Er wurde schon benutzt oder neu verschickt. Melde dich mit deiner Adresse an.",
      signIn: "Zur Anmeldung",
    },
  },
  team: {
    heading: "Einladungen",
    invite: "Einladen",
    dialog: "Jemanden einladen",
    dialogHint:
      "Die Adresse darf sich danach anmelden. Der Link in der Mail gilt sieben Tage.",
    email: "E-Mail",
    name: "Name (optional)",
    language: "Sprache der Mail",
    languages: { de: "Deutsch", en: "Englisch" },
    send: "Einladung senden",
    cancel: "Abbrechen",
    sent: (email: string) => `Einladung an ${email} ist unterwegs.`,
    resend: "Erneut senden",
    resent: (email: string) => `Neue Einladung an ${email} ist unterwegs.`,
    sending: "wird gesendet …",
    failed: "nicht zugestellt, bitte erneut senden",
    withdraw: "Zurückziehen",
    withdrawn: (email: string) => `Einladung an ${email} zurückgezogen.`,
    expired: "Link abgelaufen",
    meta: (inviter: string | null, date: string) =>
      inviter ? `Von @${inviter} · ${date}` : date,
  },
} as const;
