import { and, desc, eq, inArray, isNull, ne, type SQL, sql } from "drizzle-orm";
import type { AnyPgColumn, PgTable } from "drizzle-orm/pg-core";
import type { Saved } from "../chores/saved.ts";
import { resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { sourceVisible } from "../meetings/visibility.ts";
import type { OpContext } from "./define.ts";
import { discoverableDoc, memoryVisibility } from "./memory-visibility.ts";

/** How many passages a search returns, and how long each may be. */
export const passageLimit = 5;
const passageChars = 420;
const candidates = 12;

/** Keep the original words for compound prefixes and PostgreSQL's lexemes for snippets. */
async function passageTerms(ctx: OpContext, query: string) {
  const words = query
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter((word) => word.length >= 3);
  if (!words.length) return [];
  return resultRows<{ word: string; lexeme: string }>(
    await ctx.db.execute(sql`
      select word, lexeme
      from unnest(string_to_array(${words.join(" ")}, ' ')) with ordinality as terms(word, pos)
      cross join lateral unnest(tsvector_to_array(to_tsvector('german', word))) as stems(lexeme)
      group by word, lexeme
      order by min(pos)
      limit 8
    `),
  );
}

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

// Locate PostgreSQL's lexemes in the original spelling, including accents.
const fold = (value: string) =>
  value.toUpperCase().normalize("NFD").replace(/\p{M}/gu, "");

/** Prefer the paragraph covering most terms, then the first for title-only hits. */
function bestParagraph(text: string, lexemes: Set<string>, title = "") {
  const named = fold(title);
  let best = { passage: "", score: 0, at: -1 };
  for (const block of text.split(/\n\s*\n|\n(?=\s*[-*] )/)) {
    const paragraph = plain(block);
    if (!paragraph) continue;
    const folded = fold(paragraph);
    let score = 0;
    let titleHit = false;
    let at = -1;
    for (const part of lexemes) {
      const found = folded.indexOf(part);
      if (found < 0) {
        if (named.includes(part)) titleHit = true;
        continue;
      }
      score++;
      if (at < 0 || found < at) at = found;
    }
    // The title can locate a page, but cannot outweigh a newer fact in its body.
    if (!score && titleHit) score = 0.5;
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
  lexemes: Set<string>;
  /** Every source that has all words, best first. */
  complete: Source[];
  /** The ids to ask `savedChats` about. */
  sources: string[];
};
export const nothingFound: Found = {
  texts: [],
  lexemes: new Set(),
  complete: [],
  sources: [],
};

/**
 * The texts that answer a query: from pages (Stand, agent notes, text),
 * accepted Verlauf entries, timeline entries and ingested sources, each with
 * its source and date. Every subquery keeps to what the caller may read and to
 * the enabled areas; no vectors, German stemming plus a prefix track.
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
  const terms = await passageTerms(ctx, input.query);
  if (!terms.length) return nothingFound;
  const vis = memoryVisibility(ctx.actor);
  // A meeting's content stays with its owner (and the owner's agents) until
  // it is shared: its source, and anything that points at that source.
  const reader = ctx.actor.ownerId ?? ctx.actor.id;
  const meetingOpen = sql`not exists (select 1 from meeting m where m.source_id = ${s.timelineEntry.sourceId} and not (m.owner_id = ${reader} or m.shared_at is not null))`;
  const lexemes = new Set(terms.map((term) => fold(term.lexeme)));
  const de = sql`to_tsquery('german', ${terms.map((t) => t.word).join(" | ")})`;
  const simple = sql`to_tsquery('simple', ${terms.map((t) => `${t.word}:*`).join(" | ")})`;
  const matches = (text: unknown) =>
    sql`(to_tsvector('german', ${text}) @@ ${de} or to_tsvector('simple', ${text}) @@ ${simple})`;
  // Matching rows by id. Next to a condition no index serves, Postgres would
  // parse every row's text: it does not know what a to_tsvector costs. Texts
  // too long for the index are read one by one.
  const hits = (table: PgTable, id: AnyPgColumn, text: SQL, indexed: SQL) =>
    sql`select ${id} from ${table} where ${indexed} and ${matches(text)}
      union select ${id} from ${table} where not (${indexed}) and ${matches(text)}`;
  const rank = (text: unknown) =>
    sql`ts_rank(to_tsvector('german', ${text}), ${de}) + ts_rank(to_tsvector('simple', ${text}), ${simple})`;
  const inProject = input.project
    ? eq(s.project.slug, input.project)
    : undefined;
  const liveProject = input.includeArchived
    ? undefined
    : and(isNull(s.project.archivedAt), isNull(s.project.dormantAt));
  const pageScope = input.includeArchived
    ? and(vis.canSeeDoc(), eq(s.doc.draft, false))
    : discoverableDoc(vis);
  const docText = s.docSearchText(s.doc);
  const aliasMatch = sql`${s.doc.aliases} @> array[${input.query.trim().toLowerCase()}]::text[]`;
  const entryText = s.docEntry.text;
  const timelineText = s.taskSearchText(s.timelineEntry);

  // Ours: an index of the words says which sources match and how many of the
  // words each has. No text is read here, however many sources match.
  const words = [...new Set(terms.map(({ word }) => word))];
  const findSources = async () => {
    const matching = await ctx.db
      .select({
        id: s.source.id,
        title: s.source.title,
        at: s.source.occurredAt,
        hits: sql<number>`found.hits::int`,
      })
      .from(s.source)
      .innerJoin(
        sql`ours_source_hits(string_to_array(${words.join(" ")}, ' ')) found`,
        sql`found.source_id = ${s.source.id}`,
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
      .orderBy(
        sql`found.hits desc`,
        desc(rank(s.source.title)),
        desc(s.source.occurredAt),
      );
    return {
      best: matching.slice(0, candidates).map(({ id }) => id),
      complete: matching
        .filter(({ hits }) => hits === words.length)
        .map(({ id, title, at }) => ({ id, title, at })),
    };
  };
  if (input.onlySources) {
    const { complete } = await findSources();
    return { ...nothingFound, complete, sources: complete.map(({ id }) => id) };
  }
  // Only the best few are read, to find the paragraph that answers.
  const readSources = async () => {
    const { best, complete } = await findSources();
    const rows = best.length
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
          .where(inArray(s.source.id, best))
      : [];
    rows.sort((a, b) => best.indexOf(a.id) - best.indexOf(b.id));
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
          })
          .from(s.doc)
          .leftJoin(s.project, eq(s.project.id, s.doc.projectId))
          .where(
            and(
              pageScope,
              inProject,
              sql`${s.doc.id} in (
                select ${s.doc.id} from ${s.doc} where ${matches(docText)}
                union select ${s.doc.id} from ${s.doc} where ${aliasMatch}
              )`,
            ),
          )
          .orderBy(desc(aliasMatch), desc(rank(docText)), desc(s.doc.updatedAt))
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
          })
          .from(s.docEntry)
          .innerJoin(s.doc, eq(s.doc.id, s.docEntry.docId))
          .leftJoin(s.project, eq(s.project.id, s.doc.projectId))
          .where(
            and(
              pageScope,
              inProject,
              eq(s.docEntry.reviewState, "accepted"),
              isNull(s.docEntry.supersededById),
              matches(entryText),
            ),
          )
          .orderBy(desc(rank(entryText)), desc(s.docEntry.at))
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
      })
      .from(s.timelineEntry)
      .leftJoin(s.project, eq(s.project.id, s.timelineEntry.projectId))
      .where(
        and(
          vis.canSeeProject(),
          ne(s.timelineEntry.kind, "done"),
          meetingOpen,
          inProject,
          liveProject,
          sql`${s.timelineEntry.id} in (${hits(
            s.timelineEntry,
            s.timelineEntry.id,
            timelineText,
            s.indexableText(s.timelineEntry.title, s.timelineEntry.body),
          )})`,
        ),
      )
      .orderBy(desc(rank(timelineText)), desc(s.timelineEntry.at))
      .limit(candidates),
    readSources(),
  ]);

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
    lexemes,
    complete,
    sources: [...new Set([...rows, ...complete].map(({ id }) => id))],
  };
}

/** The best paragraphs of these texts, and the saved chats with every word. */
export function ranked(
  { texts, lexemes, complete }: Found,
  saved: Map<string, Saved>,
): { passages: Passage[]; chats: Source[] } {
  const found = texts.flatMap(
    ({ text, at, aliases, decision, ...rest }, order) => {
      if (!text?.trim()) return [];
      const best = bestParagraph(
        text,
        lexemes,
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
