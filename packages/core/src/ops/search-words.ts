import { and, or, type SQL, sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";

// Ours: what the words of a query are and which records have them. People here
// write German, English and Russian, often in one sentence, so nothing asks
// which language a query is in: every word is looked for in all three.

/** Words of a question that Postgres' own lists of small words leave out. */
const asking = new Set(
  (
    "much many us please " +
    "wann wer wem wen wessen warum wieso wieviel viel viele gibt unser unsere unserer unserem unseren " +
    "сколько какие какое каком каких каким какую какого наш наша наше наши нашу нашей нашего нашем нашим наших " +
    "мои мое моего моей моих моим моем мою кого кому чей чья чье чьи это эта эту эти этой этих который которая которое которые которых"
  ).split(" "),
);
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
  /** Words with a minus before them: a page or task must not have them. */
  without: string[];
};

const trimmed = (token: string) =>
  token
    .replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "")
    .replace(/['’]s$/u, "")
    .replaceAll("ё", "е");

/**
 * The words that count. Small words of any of the languages do not, unless
 * they stand in quotes or alone: "Wann ist das" has none, "will" is one.
 */
export async function queryWords(db: Db, query: string): Promise<Words> {
  const phrases: string[] = [];
  const without: string[] = [];
  const quoted = new Set<string>();
  const loose = query
    .toLowerCase()
    .replace(/"([^"]*)"/g, (_, phrase: string) => {
      const words = phrase.split(/\s+/).map(trimmed).filter(Boolean);
      if (words.length) phrases.push(phrase.trim());
      for (const word of words) quoted.add(word);
      return " ";
    })
    .split(/\s+/)
    .flatMap((token) => {
      const word = trimmed(token);
      if (!word) return [];
      if (!/^-[\p{L}\p{N}]/u.test(token)) return [word];
      without.push(word);
      return [];
    });
  const all = [...new Set([...quoted, ...loose])];
  if (!all.length) return { terms: [], phrases, without };
  const rows = resultRows<{ word: string; stems: string[]; small: boolean }>(
    await db.execute(sql`
      select word, german = '' or russian = '' as small, array(
        select distinct stem from unnest(tsvector_to_array(german || russian)) base,
          lateral unnest(base || ours_other_stems(base)) stem) as stems
      from jsonb_array_elements_text(${JSON.stringify(all)}::text::jsonb) with ordinality w(word, n),
        lateral (select to_tsvector('german', ours_plain(word)) german, to_tsvector('russian', ours_plain(word)) russian) v
      order by n`),
  );
  const terms = rows
    .filter(
      ({ word, small }) =>
        quoted.has(word) || all.length === 1 || !(small || asking.has(word)),
    )
    .slice(0, maxWords)
    .map(({ word, stems }) => ({ word, stems }));
  return { terms, phrases, without };
}

/** `ours_hits` for these words: the records of a kind that have any of them. */
export function hitsOf(
  what: "page" | "entry" | "task" | "timeline" | "source",
  words: string[],
) {
  return sql`ours_hits(${what}, array(select jsonb_array_elements_text(${JSON.stringify(words)}::text::jsonb)))`;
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
