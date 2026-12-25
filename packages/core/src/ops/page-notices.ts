import { type Language, t } from "@zack/i18n";
import { and, count, eq, isNull, sql } from "drizzle-orm";
import { mayEdit, mayRead } from "../acl/recipients.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { inboxSetting } from "../db/schema-ours.ts";
import { languageOfActor } from "../language.ts";
import { formatPageCard } from "../page-card-copy.ts";
import {
  type PageCard,
  reportAction,
  suggestionsAction,
} from "../page-cards.ts";
import { getConfiguredPush, sendPush } from "../push.ts";
import { aiIdentity } from "./ai-actor.ts";
import type { OpContext, RunContext } from "./define.ts";
import { stamp } from "./fields.ts";
import { memoryVisibility } from "./memory-visibility.ts";

type Doc = typeof s.doc.$inferSelect;
type InboxItem = typeof s.inboxItem.$inferSelect;

/** Whether this person may read the page: every notice about a page asks here. */
export async function mayReadPage(db: Db, personId: string, docId: string) {
  const [row] = await db
    .select({ id: s.doc.id })
    .from(s.doc)
    .where(
      and(eq(s.doc.id, docId), memoryVisibility({ id: personId }).canSeeDoc()),
    );
  return Boolean(row) && (await mayRead(db, personId, "doc", docId));
}

/** Who hears about a page: its owner, or the workspace owner if they may not change it. */
export async function pageRecipient(db: Db, ownerId: string, docId: string) {
  if (await mayEdit(db, ownerId, "doc", docId)) return ownerId;
  const [boss] = await db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(and(eq(s.actor.role, "owner"), eq(s.actor.kind, "human")))
    .orderBy(s.actor.createdAt, s.actor.id)
    .limit(1);
  return boss?.id ?? ownerId;
}

/** This person's open cards of one kind; `meta` narrows them. */
export function openPageCards(
  db: Db,
  personId: string,
  meta: { kind: PageCard["kind"]; docId?: string; key?: string },
) {
  return db
    .select()
    .from(s.inboxItem)
    .where(
      and(
        eq(s.inboxItem.actorId, personId),
        isNull(s.inboxItem.clearedAt),
        sql`${s.inboxItem.meta} @> ${JSON.stringify(meta)}::jsonb`,
      ),
    )
    .orderBy(s.inboxItem.createdAt);
}

/**
 * The one way a person is told about a page: a card, and a push under the same
 * rules as the author's `notify` (never about one's own act, none for a card
 * they already have). Returns null when the person may not read the page.
 */
export async function filePageCard(
  ctx: RunContext,
  personId: string,
  meta: PageCard,
  message: (language: Language) => string,
): Promise<InboxItem | null> {
  const { docId } = meta;
  if (docId && !(await mayReadPage(ctx.db, personId, docId))) return null;
  const card = await ctx.audit.insert("inbox_item", {
    actorId: personId,
    kind: "notice",
    action: meta.kind === "doc_report" ? reportAction : suggestionsAction,
    title: formatPageCard(meta, await languageOfActor(ctx.db, personId)),
    meta,
  });
  const push = ctx.push ?? getConfiguredPush();
  const quiet = meta.kind === "doc_suggestions" && meta.quiet;
  if (push && !quiet && personId !== ctx.actor.id)
    ctx.afterCommit.push(async (db) => {
      if (docId && !(await mayReadPage(db, personId, docId))) return;
      await sendPush(db, push, personId, (language) => ({
        title: formatPageCard(meta, language),
        body: message(language).slice(0, 300),
        path: "/inbox",
        tag: `zack-page-${card.id}`,
      }));
    });
  return card;
}

/** News on a card that sleeps wakes it, without another push. */
export const wakePageCard = (db: Db, card: InboxItem) =>
  db
    .update(s.inboxItem)
    .set({ snoozedUntil: null })
    .where(eq(s.inboxItem.id, card.id));

export async function suggestionDelivery(db: Db, personId: string) {
  const [row] = await db
    .select({ suggestions: inboxSetting.suggestions })
    .from(inboxSetting)
    .where(eq(inboxSetting.actorId, personId));
  return row?.suggestions ?? "now";
}

async function openSuggestions(ctx: OpContext, docId: string, person: string) {
  const [{ open }] = await ctx.db
    .select({ open: count() })
    .from(s.docSuggestion)
    .where(
      and(
        eq(s.docSuggestion.docId, docId),
        eq(s.docSuggestion.recipientId, person),
        isNull(s.docSuggestion.resolvedAt),
      ),
    );
  return open;
}

/**
 * Puts a suggestion that was just filed into its person's Inbox: one card per
 * page, however many wait there. False when it is left to the daily digest:
 * the person chose that, or Zack's own nightly check made it (that run ends in
 * the digest anyway).
 */
export async function cardForSuggestion(
  ctx: RunContext,
  doc: Doc,
  suggestion: typeof s.docSuggestion.$inferSelect,
): Promise<boolean> {
  const personId = suggestion.recipientId;
  if ((await suggestionDelivery(ctx.db, personId)) === "daily") return false;
  const [zack] = await ctx.db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(and(eq(s.actor.id, suggestion.authorId), aiIdentity));
  if (zack) return false;
  const [known] = await openPageCards(ctx.db, personId, {
    kind: "doc_suggestions",
    docId: doc.id,
  });
  if (known && (await openSuggestions(ctx, doc.id, personId)) > 1) {
    await wakePageCard(ctx.db, known);
    return true;
  }
  // Its suggestions expired or were taken back: this one is news again.
  if (known) await clearCard(ctx, known);
  return Boolean(
    await filePageCard(
      ctx,
      personId,
      {
        kind: "doc_suggestions",
        docId: doc.id,
        doc: doc.slug,
        docTitle: doc.title,
        ...(suggestion.importId ? { quiet: true } : {}),
      },
      (language) =>
        [
          `@${ctx.actor.handle}`,
          suggestion.reason ?? t(language, "pageReview.noReason"),
        ].join(": "),
    ),
  );
}

const clearCard = (ctx: RunContext, card: InboxItem) =>
  ctx.audit.update("inbox_item", card, {
    clearedAt: stamp(ctx),
    action: "resolved",
  });

/** The last suggestion of a page was decided: its card is done. */
export async function settleSuggestionsCard(
  ctx: RunContext,
  { docId, recipientId }: typeof s.docSuggestion.$inferSelect,
) {
  if (await openSuggestions(ctx, docId, recipientId)) return;
  for (const card of await openPageCards(ctx.db, recipientId, {
    kind: "doc_suggestions",
    docId,
  }))
    await clearCard(ctx, card);
}
