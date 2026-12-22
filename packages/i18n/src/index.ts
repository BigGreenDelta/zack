import { loadLanguage, tables } from "#tables";
import { type Language, languages } from "./languages.ts";
import type { Table } from "./tables.ts";

export { loadLanguage };

/** Every language's messages, for a page that compares stored text with both. */
export const loadAllLanguages = () => Promise.all(languages.map(loadLanguage));

export {
  defaultLanguage,
  isLanguage,
  type Language,
  languageNames,
  languages,
  matchLanguage,
  resolveLanguage,
} from "./languages.ts";

export type MessageKey = keyof Table;
/** Keys whose message has no variables: what a table of labels holds. */
export type PlainKey = Plain;
type Plain = {
  [K in MessageKey]: Table[K] extends string ? K : never;
}[MessageKey];
type WithParams = Exclude<MessageKey, Plain>;
export type MessageParams<K extends WithParams> = Table[K] extends (
  p: infer P,
) => string
  ? P
  : never;

/** A translator bound to one language. */
export type Translate = {
  <K extends Plain>(key: K): string;
  <K extends WithParams>(key: K, params: MessageParams<K>): string;
};

/**
 * The text for a key in a language. A key that does not exist, or variables
 * that do not fit the message, are compile errors.
 */
export function t<K extends Plain>(language: Language, key: K): string;
export function t<K extends WithParams>(
  language: Language,
  key: K,
  params: MessageParams<K>,
): string;
export function t(language: Language, key: string, params?: unknown): string {
  // In a browser a language may not be loaded: the other one beats no text.
  const entry = (tables[language]?.[key as MessageKey] ??
    languages.map((other) => tables[other][key as MessageKey]).find(Boolean)) as
    | string
    | ((p: unknown) => string);
  return typeof entry === "function" ? entry(params) : entry;
}

/** `t` with the language filled in, for a component or one request. */
export function translator(language: Language): Translate {
  return ((key: string, params?: unknown) =>
    (t as (l: Language, k: string, p?: unknown) => string)(
      language,
      key,
      params,
    )) as Translate;
}

export * from "./format.ts";
