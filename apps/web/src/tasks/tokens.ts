import type { parseNaturalDate } from "@zack/core/parse-date";
import type { Priority, Side } from "./model";
import {
  russianNamesDate,
  russianNeedsDate,
  russianPriorities,
  russianSides,
} from "./tokens-ru";

/** Inline composer tokens: `@jonas`, `#planning`, `!hoch`, `/sales`. */
export type TokenField = "assignee" | "project" | "priority" | "side";

export const tokenField: Record<string, TokenField> = {
  "@": "assignee",
  "#": "project",
  "!": "priority",
  "/": "side",
};

const priorityWords: Record<string, Priority> = {
  hoch: "high",
  high: "high",
  mittel: "mid",
  mid: "mid",
  medium: "mid",
  niedrig: "low",
  low: "low",
  ...russianPriorities,
};
const sideWords: Record<string, Side> = {
  sales: "sales",
  marketing: "sales",
  produkt: "produkt",
  product: "produkt",
  ...russianSides,
};

/** The token being typed right before the caret, if any. */
export function activeToken(text: string, caret: number) {
  const match = /(^|\s)([@#!/])([\p{L}\d-]*)$/u.exec(text.slice(0, caret));
  if (!match) return null;
  const start = caret - match[2].length - match[3].length;
  return {
    field: tokenField[match[2]],
    query: match[3].toLowerCase(),
    start,
    end: caret,
  };
}

/**
 * Removes `[start, end)` and tidies the spaces around it. Returns the new
 * text and where the caret goes: right where the token was.
 */
export function cutToken(text: string, start: number, end: number) {
  const before = text.slice(0, start).replace(/\s+$/, "");
  const after = text.slice(end).replace(/^\s+/, "");
  if (!before) return { text: after, caret: 0 };
  return { text: `${before} ${after}`, caret: before.length + 1 };
}

/**
 * Resolves a typed token word to a field value. Handles and slugs must match
 * exactly; priority and side accept German and English words.
 */
export function resolveToken(
  field: TokenField,
  word: string,
  known: { handles: string[]; projects: string[]; sides?: boolean },
) {
  const value = word.toLowerCase();
  if (field === "priority") return priorityWords[value] ?? null;
  if (field === "side")
    return known.sides === false ? null : (sideWords[value] ?? null);
  if (field === "assignee") return known.handles.includes(value) ? value : null;
  return known.projects.includes(value) ? value : null;
}

/** Finds every complete token in a title; returns the clean title and values. */
export function extractTokens(
  text: string,
  known: { handles: string[]; projects: string[]; sides?: boolean },
) {
  const values: Partial<Record<TokenField, string>> = {};
  const title = text
    .replace(
      /(^|\s)([@#!/])([\p{L}\d-]+)(?=\s|$)/gu,
      (whole, space: string, sign: string, word: string) => {
        const field = tokenField[sign];
        const value = resolveToken(field, word, known);
        if (!value) return whole;
        values[field] = value;
        return space;
      },
    )
    .replace(/\s+/g, " ")
    .trim();
  return { title, values };
}

type DateMatch = NonNullable<ReturnType<typeof parseNaturalDate>["match"]>;

/** Words that make a date part of the sentence: "Notizen vom Montag", "Guten Morgen". */
const namesDate = /(^|\s)(vom|von|seit|from|since|guten|good)$/iu;
/** Words that would dangle once the date after them is gone: "Folien für morgen". */
const needsDate =
  /(^|\s)(für|vor|nach|bis|zum|zur|zu|am|im|in|an|ab|um|und|oder|der|den|dem|die|das|for|before|after|by|until|on|at|of|the|and|or)$/iu;

/**
 * The date a title asks for, with the title the task then gets. A date in the
 * past or one the sentence is about ("Rechnung vom 12.12.") asks for nothing.
 * The words go only from the start or end of the title, where they are not
 * part of the sentence.
 */
export function dateInTitle(
  text: string,
  { match, today }: { match: DateMatch | null; today: string },
  known: { handles: string[]; projects: string[] },
  ignored: readonly string[] = [],
) {
  if (!match?.date || match.date < today) return null;
  if (ignored.includes(match.raw.toLowerCase())) return null;
  const before = text.slice(0, match.start).trim();
  const after = text.slice(match.end).trim();
  if (namesDate.test(before) || russianNamesDate.test(before)) return null;
  // `@jonas` or `#planning` around the date are no words of the title.
  const words = (part: string) => extractTokens(part, known).title;
  const [head, tail] = [words(before), words(after)];
  const rest = (head || tail).replace(/[\s,;:–-]+$/u, "");
  const cut =
    rest &&
    !(head && tail) &&
    !(head && (needsDate.test(rest) || russianNeedsDate.test(rest)));
  return { ...match, date: match.date, title: cut ? rest : words(text) };
}
