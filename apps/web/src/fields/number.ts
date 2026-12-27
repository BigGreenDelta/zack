import type { Language } from "@zack/i18n";

/**
 * What is typed into a number field stays as typed: "12.0" on the way to
 * "12.05" is the same number as "12", so the text cannot come from the number.
 */

/**
 * The page's own signs, as `formatNumber` writes them: 1,250.5 in English,
 * 1.250,5 in German. The other sign also counts as a decimal sign as long as
 * the text is not a number in thousands: 12,05 is 12.05 on both pages.
 */
const rules = {
  en: {
    decimal: ".",
    started: /^[+-]?\d*(,\d*)*(\.\d*)?$/,
    thousands: /^[+-]?[1-9]\d{0,2}(,\d{3})+(\.\d*)?$/,
  },
  de: {
    decimal: ",",
    started: /^[+-]?\d*(\.\d*)*(,\d*)?$/,
    thousands: /^[+-]?[1-9]\d{0,2}(\.\d{3})+(,\d*)?$/,
  },
  // "1 250,5": a space or the no-break space `formatNumber` writes.
  ru: {
    decimal: ",",
    started: /^[+-]?\d*([ \u00a0\u202f]\d*)*([.,]\d*)?$/,
    thousands: /^[+-]?[1-9]\d{0,2}([ \u00a0\u202f]\d{3})+([.,]\d*)?$/,
  },
} satisfies Record<Language, unknown>;

/** The start of a number, with a point or a comma as decimal sign. */
const plain = /^[+-]?\d*[.,]?\d*(e[+-]?\d*)?$/i;

const read = (text: string, language: Language) => {
  const { decimal, thousands } = rules[language];
  return Number(
    thousands.test(text)
      ? language === "ru"
        ? text.replace(/[ \u00a0\u202f]/g, "").replace(",", ".")
        : text.replaceAll(decimal === "." ? "," : ".", "").replace(",", ".")
      : text.replace(",", "."),
  );
};

/** Whether the field takes this text: not other signs, nor an endless number. */
export const isStarted = (text: string, language: Language) =>
  (plain.test(text) || rules[language].started.test(text)) &&
  Math.abs(read(text, language)) !== Number.POSITIVE_INFINITY;

/** The number a text stands for; null while it is empty or not yet one. */
export function typedNumber(text: string, language: Language) {
  const number = read(text, language);
  return /\d/.test(text) && Number.isFinite(number) ? number : null;
}

/** The typed text while it still means the value, else the value itself. */
export const shownNumber = (
  typed: string,
  value: number | null,
  language: Language,
) =>
  typedNumber(typed, language) === value
    ? typed
    : String(value ?? "").replace(".", rules[language].decimal);
