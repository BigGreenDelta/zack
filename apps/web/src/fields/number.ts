/**
 * What is typed into a number field stays as typed: "12.0" on the way to
 * "12.05" is the same number as "12", so the text cannot come from the number.
 */

/** The start of a number, with a point or a comma as decimal sign. */
const started = /^[+-]?\d*[.,]?\d*(e[+-]?\d*)?$/i;

export const isStarted = (text: string) => started.test(text);

/** The number a text stands for; null while it is empty or not yet one. */
export function typedNumber(text: string) {
  const plain = text.replace(",", ".");
  return /\d/.test(plain) && Number.isFinite(Number(plain))
    ? Number(plain)
    : null;
}

/** The typed text while it still means the value, else the value itself. */
export const shownNumber = (typed: string, value: number | null) =>
  typedNumber(typed) === value ? typed : String(value ?? "");
