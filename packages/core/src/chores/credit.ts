import type { Language } from "@zack/i18n";
import { and, eq, inArray, sql } from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import { type Db, resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { formatDigestLineData } from "../inbox-copy.ts";
import { aiIdentity } from "../ops/ai-actor.ts";

/** Upkeep signs as Zack AI but audits the listener. Use the creation event,
 * never a subsequent reviewer or another job for the same page. */
export const suggestionListener = sql<string | null>`(
  select a.handle from event e join actor a on a.id=e.actor_id
  where e.entity='doc_suggestion' and e.entity_id=${s.docSuggestion.id}
    and e.op='doc.upkeep' and e.via='system' and e.before is null
    and e.audience is null and a.kind='agent' and a.owner_id is not null
    and a.id<>${s.docSuggestion.authorId} limit 1)`;

type Row = {
  id: string;
  kind: string;
  sourceId: string | null;
  meetingId: string | null;
  digestLines: s.MemoryDigestLine[] | null;
  digestSummary: string | null;
};

// An import or a later task edit can share the same source. Extracted
// tasks belong to the uploader, but the AI author signs their evidence.
async function authoredCards(db: Db, rows: Row[]) {
  const ids = rows
    .filter(
      (r) =>
        r.sourceId && ["draft", "idea_draft", "suggestion"].includes(r.kind),
    )
    .map((r) => r.id);
  if (!ids.length) return new Set<string>();
  const item = s.inboxItem;
  const cards = await db
    .select({ id: item.id })
    .from(item)
    .innerJoin(s.actor, aiIdentity)
    .where(
      and(
        inArray(item.id, ids),
        sql`case ${item.kind}
      when 'draft' then exists (select from ${s.comment}
        where ${s.comment.taskId} = ${item.taskId} and ${s.comment.kind} = 'comment'
          and ${s.comment.authorId} = ${s.actor.id})
      when 'idea_draft' then exists (select from ${s.idea}
        where ${s.idea.id} = ${item.ideaId} and ${s.idea.creatorId} = ${s.actor.id})
      when 'suggestion' then exists (select from ${s.portfolioSuggestion}
        where ${s.portfolioSuggestion.id} = ${item.portfolioSuggestionId}
          and ${s.portfolioSuggestion.authorId} = ${s.actor.id})
      else false end`,
      ),
    );
  return new Set(cards.map((card) => card.id));
}

/** Only the person's displayed cards, after visibility checks and pagination. */
export async function creditInbox<T extends Row>(
  db: Db,
  person: string,
  rows: T[],
  language: Language,
) {
  const ids = rows.flatMap(
    (row) =>
      row.digestLines?.flatMap((line) =>
        line.kind === "doc_suggestion" ? [line.actionId] : [],
      ) ?? [],
  );
  if (ids.length) {
    const authors = await db
      .select({
        id: s.docSuggestion.id,
        listener: suggestionListener,
        author: s.actor.handle,
      })
      .from(s.docSuggestion)
      .innerJoin(s.actor, eq(s.actor.id, s.docSuggestion.authorId))
      .where(
        and(
          aiIdentity,
          eq(s.docSuggestion.recipientId, person),
          inArray(sql`${s.docSuggestion.id}::text`, ids),
        ),
      );
    const bySuggestion = new Map(authors.map((a) => [a.id, a]));
    for (const row of rows) {
      if (!row.digestLines) continue;
      let changed = false;
      for (const line of row.digestLines) {
        if (line.kind !== "doc_suggestion" || !line.data) continue;
        const credit = bySuggestion.get(line.actionId);
        if (!credit) continue;
        if ("author" in line.data) line.data.author = credit.author;
        line.label = formatDigestLineData(
          line.data,
          language,
          undefined,
          credit.listener,
        );
        changed = true;
      }
      if (!changed) continue;
      row.digestSummary = row.digestLines
        .map((line) => `• ${line.label}`)
        .join("\n");
    }
  }

  // The queue is server-only. Read just this person's completed attempt.
  // A multipart answer has no per-draft mapping, so require one distinct listener.
  const authored = await authoredCards(db, rows);
  const sourceKey = (row: Row) =>
    row.kind === "meeting"
      ? row.meetingId
      : authored.has(row.id)
        ? row.sourceId
        : null;
  const keys = rows.flatMap((row) => sourceKey(row) ?? []);
  const listeners = keys.length
    ? await asServer(db, async () =>
        resultRows<{ id: string; agent: string }>(
          await db.execute(sql`
      select coalesce(m.id,x.id) id, min(a.handle) agent
      from ours_chore c join actor a on a.id=c.agent_id
      join source x on x.id::text=c.subject->>'source'
        and x.meta->>'processingAttempt'=c.subject->>'attempt'
      left join meeting m on m.source_id=x.id
      where c.state='done' and c.subject->>'kind'='personal' and c.subject->>'person'=${person}
        and ${inArray(sql`coalesce(m.id,x.id)`, keys)}
      group by coalesce(m.id,x.id) having count(distinct a.id)=1`),
        ),
      )
    : [];
  const byId = new Map(listeners.map((row) => [row.id, row.agent]));
  return rows.map((row): T & { listener?: string } => {
    const listener = byId.get(sourceKey(row) ?? "");
    return listener ? { ...row, listener } : row;
  });
}
