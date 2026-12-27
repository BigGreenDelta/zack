import { and, or, type SQL, sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";

// Ours: what the words of a query are and which records have them. People here
// write German, English and Russian, often in one sentence, so nothing asks
// which language a query is in: every word is looked for in all three. Only
// whether the small words of German count depends on the others.

/** Words of a question that Postgres' own lists of small words leave out. */
const askingGerman = new Set(
  "wann wer wem wen wessen warum wieso wieviel viel viele gibt unser unsere unserer unserem unseren".split(
    " ",
  ),
);
const asking = new Set(
  (
    "much many us please also " +
    "сколько какие какое каком каких каким какую какого наш наша наше наши нашу нашей нашего нашем нашим наших " +
    "мои мое моего моей моих моим моем мою кого кому чей чья чье чьи это эта эту эти этой этих который которая которое которые которых"
  ).split(" "),
);
/** Small words of German that are words of English too: they do not make a query German. */
const shared = new Set("bin den die dies hat man war".split(" "));
const maxWords = 12;

export type Term = {
  /** As it was typed, in lower case. */
  word: string;
  /** Its stems in the three languages. */
  stems: string[];
};
export type Words = {
  terms: Term[];
  /** What stood in quotes: a page or task must say exactly this. */
  phrases: string[];
  /**
   * How many of the terms a page or task must have: as many as stood in
   * quotes, or all of them when each is a small word.
   */
  needed: number;
};

/** Raised and lowered digits as plain ones, as `ours_digits` does it. */
export const plainDigits = (text: string) =>
  text.replace(/[⁰¹²³⁴-⁹₀-₉]/g, (digit) => digit.normalize("NFKD"));

const trimmed = (token: string) =>
  plainDigits(token)
    .replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "")
    .replace(/['’]s$/u, "")
    .replaceAll("ё", "е");
/**
 * Words joined by one of these signs are words of their own: "boiler/bar",
 * "wiki:boiler". One letter alone would say little: "e-mail" is "mail".
 * Numbers, file names and addresses stay whole.
 */
const apart = (word: string) => {
  const parts = word.split(/(?<=\p{L}\p{M}*)[-/:|+&,;<>]+(?=\p{L})/u);
  const long = parts.filter((part) => part.length > 1);
  return long.length ? long : [word];
};
/** A fraction like ½ is no word of its own; no index has it. */
const isWord = (word: string) => /[\p{L}0-9]/u.test(word);

/**
 * The words that count. Small words do not, unless they stand in quotes or
 * there is nothing else: "will", "the who". Only a query of small words of
 * German has none: "Wann ist das". People here write English and Russian, so
 * what is small in German only does count as long as the query does not look
 * German: "red hat", "die cast", "MIT license".
 */
export async function queryWords(db: Db, query: string): Promise<Words> {
  const phrases: string[] = [];
  const quoted = new Set<string>();
  const loose = query
    .toLowerCase()
    .replace(/"([^"]*)"/g, (_, phrase: string) => {
      const words = phrase.split(/\s+/).map(trimmed).filter(isWord);
      if (words.length) phrases.push(phrase.trim());
      for (const word of words) quoted.add(word);
      return " ";
    })
    .split(/\s+/)
    .map(trimmed)
    .filter(isWord)
    .flatMap(apart);
  const all = [...new Set([...quoted, ...loose])];
  if (!all.length) return { terms: [], phrases, needed: 0 };
  const rows = resultRows<{
    word: string;
    stems: string[];
    german: boolean;
    small: boolean;
  }>(
    await db.execute(sql`
      select word, german = '' as german, russian = '' as small, array(
        select distinct stem from unnest(tsvector_to_array(german || russian)) base,
          lateral unnest(base || ours_other_stems(base)) stem) as stems
      from jsonb_array_elements_text(${JSON.stringify(all)}::text::jsonb) with ordinality w(word, n),
        lateral (select to_tsvector('german', ours_plain(word)) german, to_tsvector('russian', ours_plain(word)) russian) v
      order by n`),
  );
  const small = rows.filter((row) => row.small || asking.has(row.word));
  const german = rows.filter(
    (row) => (row.german && !row.small) || askingGerman.has(row.word),
  );
  // Two of its small words, not only shared ones, and more than of the others.
  const looksGerman =
    german.length > 1 &&
    german.some(({ word }) => !shared.has(word)) &&
    german.length > small.filter((row) => !row.german).length;
  const ignored = new Set([
    ...small,
    ...german.filter(({ word }) => looksGerman || askingGerman.has(word)),
  ]);
  const telling = rows.filter(
    (row) => quoted.has(row.word) || !ignored.has(row),
  );
  const onlySmall = !telling.length && (all.length === 1 || !looksGerman);
  const terms = (onlySmall ? rows : telling)
    .slice(0, maxWords)
    .map(({ word, stems }) => ({ word, stems }));
  return {
    terms,
    phrases,
    needed: onlySmall
      ? terms.length
      : terms.filter(({ word }) => quoted.has(word)).length,
  };
}

/**
 * `ours_hits` for these words: the records of a kind that have any of them.
 * Sources and timeline entries need the reader, because the meetings of others
 * must not count.
 */
export function hitsOf(
  ...[what, words, reader = null]:
    | [what: "page" | "entry" | "task", words: string[], reader?: null]
    | [what: "timeline" | "source", words: string[], reader: string]
) {
  return sql`ours_hits(${what}, array(select jsonb_array_elements_text(${JSON.stringify(words)}::text::jsonb)), ${reader}::uuid)`;
}

/** Whether a text has every one of these words. */
export const hasAll = (text: SQL, words: string[]) =>
  words.length
    ? sql`ours_words(${text}) @@ (${sql.join(
        words.map((word) => sql`ours_word_query(${word})`),
        sql` && `,
      )})`
    : sql`false`;

/** Whether one of these texts says each phrase; undefined when there is none. */
export const saysAll = (texts: SQL[], phrases: string[]) =>
  and(
    ...phrases.map((phrase) =>
      or(...texts.map((text) => sql`ours_says(${text}, ${phrase})`)),
    ),
  );

/**
 * Leaves out what has only a small part of a question's words: less than half
 * as much as the best record, or less than two fifths of it all. For a page, a
 * word in the title or the summary makes up for others that are missing. What
 * was found by its name or number stays.
 */
export function worthShowing<
  T extends { share: number | null; score?: number | null; named: boolean },
>(rows: T[]) {
  const best = Math.max(0, ...rows.map(({ share }) => share ?? 0));
  return rows.filter(
    ({ share, score, named }) =>
      named || ((share ?? 0) >= best / 2 && (score ?? share ?? 0) >= 0.4),
  );
}
