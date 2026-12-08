import type { Language } from "@zack/core/language";

/**
 * Every word Zack's mails say, in each language. Templates read from here and
 * hold no text of their own, so a mail always exists in every language.
 */
type Phrase<P = undefined> = Record<
  Language,
  P extends undefined ? string : (params: P) => string
>;

const signIn = {
  subject: { en: "Sign in to Zack", de: "Bei Zack anmelden" },
  preview: {
    en: ({ code }) => `One click and you’re in. Or use the code ${code}.`,
    de: ({ code }) => `Ein Klick und du bist drin. Oder nimm den Code ${code}.`,
  },
  heading: { en: "Sign in to Zack", de: "Bei Zack anmelden" },
  lede: {
    en: "One click and you’re in. The link works for five minutes, in the browser where you asked for it.",
    de: "Ein Klick und du bist drin. Der Link gilt fünf Minuten, in dem Browser, in dem du ihn angefordert hast.",
  },
  action: { en: "Sign in", de: "Anmelden" },
  codeLabel: { en: "Or enter this code", de: "Oder gib diesen Code ein" },
  codeHint: {
    en: "For the desktop app, or when you’re on another device.",
    de: "Für die Desktop-App oder ein anderes Gerät.",
  },
  ignore: {
    en: "Didn’t ask for this? Then just ignore it, nothing happens.",
    de: "Das warst du nicht? Dann ignoriere die Mail einfach, es passiert nichts.",
  },
} satisfies {
  subject: Phrase;
  preview: Phrase<{ code: string }>;
  heading: Phrase;
  lede: Phrase;
  action: Phrase;
  codeLabel: Phrase;
  codeHint: Phrase;
  ignore: Phrase;
};

const code = {
  subject: {
    en: ({ code }) => `${code} is your Zack code`,
    de: ({ code }) => `${code} ist dein Zack-Code`,
  },
  preview: {
    en: "Enter it in Zack. It works for five minutes.",
    de: "Gib ihn in Zack ein. Er gilt fünf Minuten.",
  },
  heading: { en: "Your sign-in code", de: "Dein Anmeldecode" },
  lede: {
    en: "Enter it in Zack. It works for five minutes.",
    de: "Gib ihn in Zack ein. Er gilt fünf Minuten.",
  },
} satisfies {
  subject: Phrase<{ code: string }>;
  preview: Phrase;
  heading: Phrase;
  lede: Phrase;
};

const invitation = {
  subject: {
    en: ({ inviter }) => `${inviter} invited you to Zack`,
    de: ({ inviter }) => `${inviter} lädt dich zu Zack ein`,
  },
  preview: {
    en: "Your tasks, your team’s knowledge and your hours, in one calm place.",
    de: "Deine Aufgaben, das Wissen deines Teams und deine Zeit, an einem ruhigen Ort.",
  },
  heading: {
    en: ({ inviter }) => `${inviter} invited you to Zack`,
    de: ({ inviter }) => `${inviter} hat dich zu Zack eingeladen`,
  },
  lede: {
    en: "It’s where you see what’s on your plate today, find what the team knows and keep track of your time.",
    de: "Hier siehst du, was heute für dich ansteht, findest, was das Team weiß, und behältst deine Zeit im Blick.",
  },
  action: { en: "Get started", de: "Loslegen" },
  expiry: {
    en: "The link works once, for seven days. After that, sign in with this address as usual.",
    de: "Der Link gilt einmal und sieben Tage lang. Danach meldest du dich einfach mit dieser Adresse an.",
  },
  desktop: {
    en: "Zack also comes as an app for Mac, Windows and Linux.",
    de: "Zack gibt es auch als App für Mac, Windows und Linux.",
  },
  desktopLink: { en: "Get the desktop app", de: "Desktop-App laden" },
  ignore: {
    en: "Not expecting this? Just ignore it.",
    de: "Nicht erwartet? Dann ignoriere die Mail einfach.",
  },
} satisfies {
  subject: Phrase<{ inviter: string }>;
  preview: Phrase;
  heading: Phrase<{ inviter: string }>;
  lede: Phrase;
  action: Phrase;
  expiry: Phrase;
  desktop: Phrase;
  desktopLink: Phrase;
  ignore: Phrase;
};

const shared = {
  sentFrom: {
    en: ({ host }) => `Sent by Zack at ${host}`,
    de: ({ host }) => `Gesendet von Zack auf ${host}`,
  },
  markAlt: { en: "Zack", de: "Zack" },
} satisfies {
  sentFrom: Phrase<{ host: string }>;
  markAlt: Phrase;
};

export const copy = { signIn, code, invitation, shared };
