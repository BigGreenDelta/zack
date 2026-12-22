import * as both from "./generated/both.ts";
import { de } from "./generated/de.ts";
import { en } from "./generated/en.ts";
import type { Language } from "./languages.ts";
import { helpers } from "./runtime.ts";

const english = helpers("en");
const german = helpers("de");
const tableEn = { ...both.en(english), ...en(english) };

export type Table = typeof tableEn;

/** Every message in every language: what servers, tools and tests use. */
export const tables: Record<Language, Table> = {
  en: tableEn,
  de: { ...both.de(german), ...de(german) },
};

/** Nothing to load here; the browser's twin is `tables.browser.ts`. */
export async function loadLanguage(_language: Language) {}
