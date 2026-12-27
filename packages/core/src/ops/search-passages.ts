import { and, desc, eq, inArray, isNull, ne, or, sql } from "drizzle-orm";
import type { Saved } from "../chores/saved.ts";
import * as s from "../db/schema.ts";
import { sourceVisible } from "../meetings/visibility.ts";
import type { OpContext } from "./define.ts";
import { discoverableDoc, memoryVisibility } from "./memory-visibility.ts";
import { hitsOf, plainDigits, queryWords, type Term } from "./search-words.ts";

/** How many passages a search returns, and how long each may be. */
export const passageLimit = 5;
const passageChars = 420;
const candidates = 12;
/** Ours: the share of a query's telling words that makes a saved chat an answer. */
const nearlyAll = 0.6;

export type Passage = {
  type: "page" | "entry" | "timeline" | "source";
  title: string;
  project: string | null;
  passage: string;
  /** Where the statement comes from, as its author gave it. */
  source: string | null;
  /** When it was said or last changed, YYYY-MM-DD. */
  date: string;
  /** The form doc.remember takes to cite it, where one exists. */
  ref?: string;
  open: string;
};

type Source = { id: string; title: string; at: string };

type Text = Omit<Passage, "passage" | "date"> & {
  text: string | null;
  aliases?: string[];
  decision?: boolean;
  /** When it was said or last changed; ties go to the newer statement. */
  at: string | Date;
};

function day(value: string | Date) {
  return new Date(value).toISOString().slice(0, 10);
}

function plain(text: string) {
  return text
    .replace(/<[^>]+>/g, " ")
    .replace(/\[\[([^\]|]+)\|([^\]]+)\]\]/g, "$2")
    .replace(/\[\[([^\]]+)\]\]/g, "$1")
    .replace(/[*_`>#]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

const fold = (value: string) =>
  plainDigits(value).toUpperCase().normalize("NFD").replace(/\p{M}/gu, "");
const letter = /[\p{L}\p{N}]/u;

/** Ours: one word of the query as a paragraph may have it. */
type Needle = {
  word: string;
  stems: string[];
  /** What a file name or an address is made of, where it is not found whole. */
  parts: string[];
  weight: number;
};
const needleOf = (term: Term, weight: number): Needle => {
  const word = fold(term.word);
  // "happi" is the stem of "happy".
  const stems = term.stems.map((stem) =>
    fold(stem).replace(/(?<=[A-Z]{2})I$/, ""),
  );
  return {
    word,
    stems: [...new Set(stems)].filter((stem) => stem !== word),
    parts: word.split(/[^\p{L}\p{N}]+/u),
    weight,
  };
};

/**
 * Where a folded text has the word: one that begins with it, or its stem with
 * a short ending. "cat" is in "cats" and "Katzen" in "Katze", but "eat" is not
 * in "weather".
 */
function locate(
  text: string,
  { word, stems, parts }: Pick<Needle, "word" | "stems" | "parts">,
): number {
  let first = -1;
  const look = (part: string, ending: number) => {
    for (
      let at = text.indexOf(part);
      at >= 0 && (first < 0 || at < first);
      at = text.indexOf(part, at + 1)
    ) {
      if (at && letter.test(text[at - 1])) continue;
      let end = at + part.length;
      while (end - at - part.length <= ending && letter.test(text[end] ?? ""))
        end++;
      if (end - at - part.length <= ending) first = at;
    }
  };
  // One letter or digit stands for itself only.
  look(word, word.length > 1 ? Number.POSITIVE_INFINITY : 0);
  for (const stem of stems) if (stem.length > 1) look(stem, 3);
  if (first >= 0 || parts.length < 2) return first;
  const each = parts.map((part) =>
    locate(text, { word: part, stems: [], parts: [] }),
  );
  return Math.min(...each);
}

/** Prefer the paragraph covering most terms, then the first for title-only hits. */
function bestParagraph(text: string, needles: Needle[], title = "") {
  const names = fold(title);
  const named = new Set(needles.filter((needle) => locate(names, needle) >= 0));
  let best = { passage: "", score: 0, at: -1 };
  for (const block of text.split(/\n\s*\n|\n(?=\s*[-*] )/)) {
    const paragraph = plain(block);
    if (!paragraph) continue;
    const folded = fold(paragraph);
    let score = 0;
    let titled = 0;
    let at = -1;
    for (const needle of needles) {
      const found = locate(folded, needle);
      if (found < 0) {
        if (named.has(needle)) titled += needle.weight;
        continue;
      }
      score += needle.weight;
      if (at < 0 || found < at) at = found;
    }
    // The title can locate a page, but cannot outweigh a newer fact in its body.
    if (!score) score = titled / 1000;
    if (score > best.score) best = { passage: paragraph, score, at };
  }
  if (!best.score) return best;
  const { passage } = best;
  if (passage.length <= passageChars) return best;
  const at = Math.max(best.at, 0);
  const start = Math.max(0, Math.min(at - 80, passage.length - passageChars));
  const slice = passage.slice(start, start + passageChars - 2).trim();
  return {
    ...best,
    passage: `${start > 0 ? "…" : ""}${slice}${start + passageChars - 2 < passage.length ? "…" : ""}`,
  };
}

/**
 * Ours: what the text search found, before it is known which sources are saved
 * chats. That needs the server's rights for a moment, so `search` asks for it
 * once nothing else of the search uses the connection, and `ranked` goes on.
 */
export type Found = {
  texts: Text[];
  needles: Needle[];
  /** Every source that has all words, best first. */
  complete: Source[];
  /** The ids to ask `savedChats` about. */
  sources: string[];
};
export const nothingFound: Found = {
  texts: [],
  needles: [],
  complete: [],
  sources: [],
};

/**
 * The texts that answer a query: from pages (Stand, agent notes, text),
 * accepted Verlauf entries, timeline entries and ingested sources, each with
 * its source and date. Every subquery keeps to what the caller may read and to
 * the enabled areas; no vectors, only words (ours: search-words.ts).
 */
export async function findTexts(
  ctx: OpContext,
  input: {
    query: string;
    project?: string;
    includeArchived?: boolean;
    wiki: boolean;
    /** Ours: only `complete`, without reading a single text. */
    onlySources?: boolean;
  },
): Promise<Found> {
  const { terms } = await queryWords(ctx.db, input.query);
  if (!terms.length) return nothingFound;
  const vis = memoryVisibility(ctx.actor);
  // A meeting's content stays with its owner (and the owner's agents) until
  // it is shared: its source, and anything that points at that source.
  const reader = ctx.actor.ownerId ?? ctx.actor.id;
  const meetingOpen = sql`not exists (select 1 from meeting m where m.source_id = ${s.timelineEntry.sourceId} and not (m.owner_id = ${reader} or m.shared_at is not null))`;
  const words = terms.map(({ word }) => word);
  // Ours: what a word counts for, by how few of the pages, facts, timeline
  // entries and sources have it.
  const rarities: number[][] = [];
  const rarity = sql<number[]>`found.rarity`;
  const score = sql`found.score desc nulls last`;
  const inProject = input.project
    ? eq(s.project.slug, input.project)
    : undefined;
  const liveProject = input.includeArchived
    ? undefined
    : and(isNull(s.project.archivedAt), isNull(s.project.dormantAt));
  const pageScope = input.includeArchived
    ? and(vis.canSeeDoc(), eq(s.doc.draft, false))
    : discoverableDoc(vis);
  const aliasMatch = sql`${s.doc.aliases} @> array[${input.query.trim().toLowerCase()}]::text[]`;

  // Ours: indexes of the words say which sources match and how many of the
  // words each has. No text is read here, however many sources match.
  const findSources = async () => {
    const matching = await ctx.db
      .select({
        id: s.source.id,
        title: s.source.title,
        at: s.source.occurredAt,
        hits: sql<number>`found.hits`,
        share: sql<number>`found.share`,
        rarity,
      })
      .from(s.source)
      .innerJoin(
        sql`${hitsOf("source", words, reader)} found`,
        sql`found.id = ${s.source.id}`,
      )
      .leftJoin(s.project, eq(s.project.id, s.source.projectId))
      .where(
        and(
          vis.canSeeProject(),
          ne(s.source.status, "failed"),
          sourceVisible(reader),
          inProject,
          liveProject,
        ),
      )
      .orderBy(sql`found.share desc`, score, desc(s.source.occurredAt));
    if (matching.length) rarities.push(matching[0].rarity);
    // A chat with every word, or with nearly all that tells them apart.
    return {
      top: matching.slice(0, candidates).map(({ id }) => id),
      complete: matching
        .filter(
          ({ hits, share }) => hits === words.length || share >= nearlyAll,
        )
        .map(({ id, title, at }) => ({ id, title, at })),
    };
  };
  if (input.onlySources) {
    const { complete } = await findSources();
    return { ...nothingFound, complete, sources: complete.map(({ id }) => id) };
  }
  // Only the best few are read, to find the paragraph that answers.
  const readSources = async () => {
    const { top, complete } = await findSources();
    const rows = top.length
      ? await ctx.db
          .select({
            id: s.source.id,
            kind: s.source.kind,
            title: s.source.title,
            text: s.source.text,
            occurredAt: s.source.occurredAt,
            project: s.project.slug,
          })
          .from(s.source)
          .leftJoin(s.project, eq(s.project.id, s.source.projectId))
          .where(inArray(s.source.id, top))
      : [];
    rows.sort((a, b) => top.indexOf(a.id) - top.indexOf(b.id));
    return { rows, complete };
  };

  const [pages, entries, timeline, sources] = await Promise.all([
    input.wiki
      ? ctx.db
          .select({
            slug: s.doc.slug,
            aliases: s.doc.aliases,
            title: s.doc.title,
            project: s.project.slug,
            standMd: s.doc.standMd,
            standSources: s.doc.standSources,
            standUpdatedAt: s.doc.standUpdatedAt,
            agentNotes: s.doc.agentNotes,
            agentNotesUpdatedAt: s.doc.agentNotesUpdatedAt,
            bodyMd: s.doc.bodyMd,
            updatedAt: s.doc.updatedAt,
            rarity,
          })
          .from(s.doc)
          .leftJoin(
            sql`${hitsOf("page", words)} found`,
            sql`found.id = ${s.doc.id}`,
          )
          .leftJoin(s.project, eq(s.project.id, s.doc.projectId))
          .where(
            and(
              pageScope,
              inProject,
              or(sql`found.id is not null`, aliasMatch),
            ),
          )
          .orderBy(desc(aliasMatch), score, desc(s.doc.updatedAt))
          .limit(candidates)
      : [],
    input.wiki
      ? ctx.db
          .select({
            id: s.docEntry.id,
            kind: s.docEntry.kind,
            at: s.docEntry.at,
            text: s.docEntry.text,
            source: s.docEntry.source,
            sourceRef: s.docEntry.sourceRef,
            saidBy: s.docEntry.saidBy,
            slug: s.doc.slug,
            title: s.doc.title,
            project: s.project.slug,
            rarity,
          })
          .from(s.docEntry)
          .innerJoin(
            sql`${hitsOf("entry", words)} found`,
            sql`found.id = ${s.docEntry.id}`,
          )
          .innerJoin(s.doc, eq(s.doc.id, s.docEntry.docId))
          .leftJoin(s.project, eq(s.project.id, s.doc.projectId))
          .where(
            and(
              pageScope,
              inProject,
              eq(s.docEntry.reviewState, "accepted"),
              isNull(s.docEntry.supersededById),
            ),
          )
          .orderBy(score, desc(s.docEntry.at))
          .limit(candidates)
      : [],
    ctx.db
      .select({
        id: s.timelineEntry.id,
        at: s.timelineEntry.at,
        kind: s.timelineEntry.kind,
        title: s.timelineEntry.title,
        body: s.timelineEntry.body,
        project: s.project.slug,
        rarity,
      })
      .from(s.timelineEntry)
      .innerJoin(
        sql`${hitsOf("timeline", words, reader)} found`,
        sql`found.id = ${s.timelineEntry.id}`,
      )
      .leftJoin(s.project, eq(s.project.id, s.timelineEntry.projectId))
      .where(
        and(
          vis.canSeeProject(),
          ne(s.timelineEntry.kind, "done"),
          meetingOpen,
          inProject,
          liveProject,
        ),
      )
      .orderBy(score, desc(s.timelineEntry.at))
      .limit(candidates),
    readSources(),
  ]);

  for (const rows of [pages, entries, timeline]) {
    const row = rows.find(({ rarity }) => rarity);
    if (row) rarities.push(row.rarity);
  }
  const needles = terms.map((term, n) =>
    needleOf(
      term,
      rarities.reduce((sum, each) => sum + each[n], 0) /
        Math.max(1, rarities.length),
    ),
  );

  const texts: Text[] = [
    ...pages.flatMap((page): Text[] => {
      const base = {
        type: "page" as const,
        title: page.title,
        aliases: page.aliases,
        project: page.project,
        ref: `wiki:${page.slug}`,
        open: `doc.get ${page.slug}`,
      };
      return [
        {
          ...base,
          text: page.standMd,
          source: page.standSources.join(", ") || null,
          at: page.standUpdatedAt ?? page.updatedAt,
        },
        {
          ...base,
          text: page.bodyMd,
          source: null,
          at: page.updatedAt,
        },
        {
          ...base,
          text: page.agentNotes,
          source: null,
          at: page.agentNotesUpdatedAt ?? page.updatedAt,
        },
      ];
    }),
    ...entries.map(
      (entry): Text => ({
        type: "entry",
        decision: entry.kind === "decision" || entry.kind === "correction",
        title: entry.title,
        project: entry.project,
        text: entry.text,
        source:
          [
            entry.saidBy && `said by ${entry.saidBy}`,
            entry.source,
            entry.sourceRef,
          ]
            .filter(Boolean)
            .join(" · ") || null,
        at: entry.at,
        ref: `entry:${entry.id}`,
        open: `doc.get ${entry.slug}`,
      }),
    ),
    ...timeline.map(
      (item): Text => ({
        type: "timeline",
        title: item.title,
        project: item.project,
        text: `${item.title}\n\n${item.body ?? ""}`,
        source: item.kind,
        at: item.at,
        open: `timeline.list${item.project ? ` ${item.project}` : ""}`,
      }),
    ),
    ...sources.rows.map(
      (source): Text => ({
        type: "source",
        title: source.title,
        project: source.project,
        text: `${source.title}\n\n${source.text}`,
        source: source.kind,
        at: source.occurredAt,
        ref: `source:${source.id}`,
        open: `source.get ${source.id} --text`,
      }),
    ),
  ];
  const { rows, complete } = sources;
  return {
    texts,
    needles,
    complete,
    sources: [...new Set([...rows, ...complete].map(({ id }) => id))],
  };
}

/** The best paragraphs of these texts, and the saved chats with every word. */
export function ranked(
  { texts, needles, complete }: Found,
  saved: Map<string, Saved>,
): { passages: Passage[]; chats: Source[] } {
  const found = texts.flatMap(
    ({ text, at, aliases, decision, ...rest }, order) => {
      if (!text?.trim()) return [];
      const best = bestParagraph(
        text,
        needles,
        [rest.title, ...(aliases ?? [])].join(" "),
      );
      const time = new Date(at).getTime();
      return best.score
        ? [
            {
              ...rest,
              passage: best.passage,
              date: day(at),
              score: best.score,
              decision: Number(!!decision),
              time,
              order,
            },
          ]
        : [];
    },
  );
  // Ours: a page comes before the chat it was filed from when both say as much.
  const chat = new Set([...saved.keys()].map((id) => `source:${id}`));
  const isChat = ({ ref = "" }) => Number(chat.has(ref));
  // For equal coverage prefer accepted decisions and corrections, then recency.
  found.sort(
    (a, b) =>
      b.score - a.score ||
      isChat(a) - isChat(b) ||
      b.decision - a.decision ||
      b.time - a.time ||
      a.order - b.order,
  );
  const seen = new Set<string>();
  const result: Passage[] = [];
  for (const {
    score: _score,
    decision: _decision,
    time: _time,
    order: _order,
    ...hit
  } of found) {
    const key = hit.passage.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(hit);
    if (result.length === passageLimit) break;
  }
  return {
    passages: result,
    chats: complete.filter(({ id }) => saved.has(id)).slice(0, passageLimit),
  };
}
