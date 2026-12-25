import { isNotNull, or, type SQLWrapper, sql } from "drizzle-orm";
import * as s from "./schema.ts";

/**
 * A suggestions card is listed only while a suggestion waits on its page, so
 * one that expired, was taken back or came back by an undo needs no extra step.
 * A report on a page is listed while the page is there.
 */
export const visibleSuggestionsCard = () =>
  or(
    sql`${s.inboxItem.meta}->>'kind' is distinct from 'doc_suggestions'
      and (${s.inboxItem.meta}->>'kind' is distinct from 'doc_report'
        or ${s.inboxItem.meta}->>'docId' is null
        or exists (
          select 1 from ${s.doc} page
          where page.id::text = ${s.inboxItem.meta}->>'docId'
            and page.archived_at is null
        ))`,
    isNotNull(s.inboxItem.clearedAt),
    sql`exists (
      select 1 from ${s.docSuggestion} waiting
      join ${s.doc} page on page.id = waiting.doc_id
      where page.id::text = ${s.inboxItem.meta}->>'docId'
        and waiting.recipient_id = ${s.inboxItem.actorId}
        and waiting.resolved_at is null and page.archived_at is null
    )`,
  );

/** With the wiki switched off, no card speaks about its pages. */
export const notAPageCard = (meta: SQLWrapper) =>
  sql`coalesce((${meta})::jsonb->>'kind', '') not in ('doc_suggestions', 'doc_report')`;

/**
 * A suggestion its person was already shown on a card: the daily digest leaves
 * it out. A card shows what waited when it was open.
 */
export const suggestionHadCard = () => sql`exists (
  select 1 from ${s.inboxItem} card
  where card.actor_id = ${s.docSuggestion.recipientId}
    and card.meta->>'kind' = 'doc_suggestions'
    and card.meta->>'docId' = ${s.docSuggestion.docId}::text
    and (card.cleared_at is null
      or (card.created_at <= ${s.docSuggestion.createdAt}
        and card.cleared_at >= ${s.docSuggestion.createdAt}))
)`;
