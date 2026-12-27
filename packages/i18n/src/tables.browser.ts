import * as both from "./generated/both.ts";
import { ru as bothRu } from "./generated/both-ru.ts";
import type { Language } from "./languages.ts";
import { helpers } from "./runtime.ts";
import type { Table } from "./tables.ts";

/**
 * The browser's tables. A person reads one language, so the other is not
 * downloaded: a language is complete once `loadLanguage` has settled, which
 * the client entry awaits before React starts.
 */
export const tables = {
  en: both.en(helpers("en")),
  de: both.de(helpers("de")),
  ru: bothRu(helpers("ru")),
} as Record<Language, Table>;

const sources = {
  en: () => import("./generated/en.ts").then((m) => m.en),
  de: () => import("./generated/de.ts").then((m) => m.de),
  ru: () => import("./generated/ru.ts").then((m) => m.ru),
};
const loading: Partial<Record<Language, Promise<void>>> = {};

export function loadLanguage(language: Language): Promise<void> {
  loading[language] ??= sources[language]().then(
    (messages) => {
      Object.assign(tables[language], messages(helpers(language)));
    },
    (error) => {
      // A failed download may be tried again.
      delete loading[language];
      throw error;
    },
  );
  return loading[language];
}
