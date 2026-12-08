/**
 * Near-duplicate text, the way Postgres' pg_trgm measures it: lower-cased
 * words, each padded with two spaces in front and one behind, cut into
 * three-character pieces; similarity is the share of pieces two texts have
 * in common (shared / all distinct). Word order does not matter.
 *
 * Written in TypeScript so tasks and timeline entries need no database
 * extension; it returns exactly what pg_trgm's `similarity()` returns. The
 * wiki's page check (`findDuplicateDoc` on the memory branch) computes the
 * same number in SQL with `pageThresholds`; when that branch lands, both are
 * `nearDuplicate` with their thresholds.
 */
export type Thresholds = {
  /** A title this close names the same thing. */
  title: number;
  /** A body (or a page's Stand) this close says the same thing… */
  body: number;
  /** …when both have at least this many characters to compare. */
  minBody: number;
};

/** Pages are named by nouns: 0.55 on the title (findDuplicateDoc). */
export const pageThresholds: Thresholds = {
  title: 0.55,
  body: 0.5,
  minBody: 40,
};

/**
 * Tasks and timeline entries differ by their verb: "Angebot an X schicken"
 * and "Angebot an X nachfassen" score 0.59, "Termin mit X vereinbaren" and
 * "… absagen" 0.59, while reworded twins scored 0.64 to 0.82 (tested with
 * German titles in similar.test.ts). Hence 0.6 on the title.
 */
export const workThresholds: Thresholds = { ...pageThresholds, title: 0.6 };

/** How much of a body is compared, as findDuplicateDoc does. */
const bodySample = 1200;

export function trigrams(text: string) {
  const grams = new Set<string>();
  for (const word of text.toLocaleLowerCase("de").match(/[\p{L}\p{N}]+/gu) ??
    []) {
    const padded = `  ${word} `;
    for (let i = 0; i + 3 <= padded.length; i++)
      grams.add(padded.slice(i, i + 3));
  }
  return grams;
}

export function similarity(a: string, b: string) {
  const left = trigrams(a);
  const right = trigrams(b);
  if (!left.size || !right.size) return 0;
  let shared = 0;
  for (const gram of left) if (right.has(gram)) shared++;
  return shared / (left.size + right.size - shared);
}

const sample = (text: string | null | undefined) =>
  (text ?? "").trim().slice(0, bodySample);

/**
 * The candidate that most likely says the same as `input`: its title is at
 * least `limits.title` close, or both bodies are long enough and at least
 * `limits.body` close. Null when none is.
 */
export function nearDuplicate<
  T extends { title: string; body?: string | null },
>(
  input: { title: string; body?: string | null },
  candidates: readonly T[],
  limits: Thresholds,
) {
  const body = sample(input.body);
  let best: { item: T; score: number } | null = null;
  for (const item of candidates) {
    const titleScore = similarity(input.title, item.title);
    const other = sample(item.body);
    const bodyScore =
      body.length >= limits.minBody &&
      other.length >= limits.minBody
        ? similarity(body, other)
        : 0;
    if (
      titleScore < limits.title &&
      bodyScore < limits.body
    )
      continue;
    const score = Math.max(titleScore, bodyScore);
    if (!best || score > best.score) best = { item, score };
  }
  return best;
}
