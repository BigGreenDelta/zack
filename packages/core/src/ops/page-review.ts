import { createHash } from "node:crypto";
import { type Language, t } from "@zack/i18n";
import { and, asc, count, eq, gte, inArray, isNull, sql } from "drizzle-orm";
import { z } from "zod";
import { areaDisabled, isAreaOn } from "../areas.ts";
import { suggestionListener } from "../chores/credit.ts";
import { correctionReason, correctionTask } from "../correction-label.ts";
import * as s from "../db/schema.ts";
import { inboxSetting } from "../db/schema-ours.ts";
import { conflict } from "../errors.ts";
import { languageOfActor } from "../language.ts";
import type { ReportCard } from "../page-cards.ts";
import { taskLabels } from "../task-keys.ts";
import { fieldLimits } from "../text-limits.ts";
import { defineOp, idempotencyKey, type OpContext } from "./define.ts";
import { human, slug } from "./fields.ts";
import {
  docEffectiveOwnerId,
  findDoc,
  getMemorySettings,
  guardMemoryText,
  workspaceDayStartUtc,
} from "./memory-core.ts";
import { memoryVisibility } from "./memory-visibility.ts";
import {
  filePageCard,
  mayReadPage,
  openPageCards,
  suggestionDelivery,
  wakePageCard,
} from "./page-notices.ts";
import { activeRecipient } from "./recipients.ts";
import {
  pageMovedOn,
  shownChange,
  suggestedChanges,
} from "./suggestion-changes.ts";

/** A playbook as lines of text, so that every change in it shows. */
function playbookText(playbook: s.DocPlaybook, language: Language) {
  return [
    playbook.purpose,
    playbook.whenToUse,
    ...playbook.requires.map((item) => `- ${item}`),
    ...playbook.steps.flatMap((step, index) => {
      const facts = [
        step.weight &&
          t(language, "pageReview.stepWeight", { weight: step.weight }),
        step.defaultAssignee &&
          t(language, "pageReview.stepWho", { who: step.defaultAssignee }),
        step.dayOffset !== undefined &&
          t(language, "pageReview.stepDay", { day: step.dayOffset }),
        step.requiresApproval && t(language, "pageReview.stepApproval"),
      ].filter(Boolean);
      return [
        `${index + 1}. ${step.title}`,
        ...(facts.length ? [`   ${facts.join(" · ")}`] : []),
        ...(step.body ? [`   ${step.body}`] : []),
      ];
    }),
  ].join("\n");
}

const preview = defineOp({
  name: "suggestion.preview",
  mcp: "code-only",
  summary:
    "Show what each suggestion that waits on you would change on a page, old and new.",
  kind: "read",
  positional: ["doc"],
  input: z.strictObject({ doc: slug }),
  async handler(ctx, input) {
    // `suggestion` is not a wiki name, but this one reads a page.
    if (!(await isAreaOn(ctx.db, "wiki"))) throw areaDisabled("wiki");
    const vis = memoryVisibility(ctx.actor);
    const doc = await findDoc(ctx, input.doc);
    const rows = await ctx.db
      .select({
        suggestion: s.docSuggestion,
        author: s.actor.handle,
        authorKind: s.actor.kind,
        listener: suggestionListener,
      })
      .from(s.docSuggestion)
      .innerJoin(s.doc, eq(s.doc.id, s.docSuggestion.docId))
      .innerJoin(s.actor, eq(s.actor.id, s.docSuggestion.authorId))
      .where(
        and(
          vis.canSeeDoc(),
          eq(s.docSuggestion.docId, doc.id),
          eq(s.docSuggestion.recipientId, ctx.actor.id),
          isNull(s.docSuggestion.resolvedAt),
        ),
      )
      .orderBy(asc(s.docSuggestion.createdAt), asc(s.docSuggestion.id));
    const language =
      ctx.readerLanguage ?? (await languageOfActor(ctx.db, ctx.actor));
    // A source is an entry of the page's history: show its words, not its id.
    const sourceIds = [
      ...new Set([
        ...doc.standSources,
        ...rows.flatMap(({ suggestion }) => suggestion.standSources ?? []),
      ]),
    ];
    const entries = new Map(
      sourceIds.length
        ? (
            await ctx.db
              .select({
                id: s.docEntry.id,
                text: s.docEntry.text,
                source: s.docEntry.source,
              })
              .from(s.docEntry)
              .where(inArray(sql`${s.docEntry.id}::text`, sourceIds))
          ).map((row) => [row.id, `${row.text} (${row.source})`])
        : [],
    );
    const merged = rows.flatMap(
      ({ suggestion }) => suggestion.mergeDocId ?? [],
    );
    const duplicates = new Map(
      merged.length
        ? (
            await ctx.db
              .select({ id: s.doc.id, slug: s.doc.slug, title: s.doc.title })
              .from(s.doc)
              .where(and(vis.canSeeDoc(), inArray(s.doc.id, merged)))
          ).map(({ id, ...page }) => [id, page])
        : [],
    );
    const key = await taskLabels(
      ctx.db,
      rows.map(({ suggestion }) =>
        correctionTask(suggestion.correction?.label),
      ),
    );
    const words = (
      value: ReturnType<typeof suggestedChanges>[number]["after"],
    ) =>
      value === null || typeof value === "string"
        ? value
        : Array.isArray(value)
          ? value.map((id) => entries.get(id) ?? id).join("\n")
          : playbookText(value, language);
    return {
      doc: doc.slug,
      title: doc.title,
      suggestions: rows.map(({ suggestion, author, authorKind, listener }) => ({
        id: suggestion.id,
        author,
        authorKind,
        ...(listener ? { listener } : {}),
        reason: correctionReason(
          suggestion.reason,
          suggestion.correction?.label,
          key,
        ),
        createdAt: suggestion.createdAt,
        /** Send it with suggestion.apply: only this difference is applied. */
        shown: shownChange(doc, suggestion),
        /** The page changed after the suggestion was written. */
        pageChanged: pageMovedOn(doc, suggestion),
        /** The duplicate page that accepting archives into this one. */
        merges: suggestion.mergeDocId
          ? (duplicates.get(suggestion.mergeDocId) ?? null)
          : null,
        fields: suggestedChanges(doc, suggestion).map(
          ({ field, before, after }) => ({
            field,
            before: words(before),
            after: words(after),
          }),
        ),
      })),
    };
  },
});

/** The same words to the same page are the same report, however they are spaced. */
const reportKey = (docId: string | undefined, text: string) =>
  createHash("sha256")
    .update(
      `${docId ?? ""}\0${text
        .toLowerCase()
        .normalize("NFKC")
        .replace(/[^\p{L}\p{N}]+/gu, " ")
        .trim()}`,
    )
    .digest("base64url")
    .slice(0, 22);

/** Where everybody looked, one place per line, as long as it fits. */
function allLooked(before: string | undefined, looked: string | undefined) {
  if (!before || !looked || before.split("\n").includes(looked))
    return before ?? looked;
  const all = `${before}\n${looked}`;
  return all.length <= fieldLimits.pageReportLooked ? all : before;
}

/** The active person who hears about it: the page's owner, else the workspace owner. */
async function reportRecipient(
  ctx: OpContext,
  doc: typeof s.doc.$inferSelect | null,
) {
  const owners = await ctx.db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(and(eq(s.actor.role, "owner"), eq(s.actor.kind, "human")))
    .orderBy(asc(s.actor.createdAt), asc(s.actor.id));
  for (const id of [
    ...(doc ? [await docEffectiveOwnerId(ctx, doc)] : []),
    ...owners.map((row) => row.id),
  ]) {
    const person = await activeRecipient(ctx.db, id);
    if (person && (!doc || (await mayReadPage(ctx.db, id, doc.id))))
      return person;
  }
  return conflict(
    "Nobody who can read this page is there to receive the report.",
  );
}

const report = defineOp({
  name: "doc.report",
  summary:
    "Report that a page is wrong or incomplete, or that a search found nothing.",
  kind: "write",
  positional: ["text"],
  input: z.strictObject({
    text: z
      .string()
      .trim()
      .min(1)
      .max(fieldLimits.pageReport)
      .describe("What is missing or wrong."),
    doc: slug.optional(),
    looked: z
      .string()
      .trim()
      .min(1)
      .max(fieldLimits.pageReportLooked)
      .optional()
      .describe("Searches and pages you tried in Zack."),
    idempotencyKey: idempotencyKey.optional(),
  }),
  async handler(ctx, { text, looked, doc: ref }) {
    guardMemoryText(ctx, { text, looked });
    const doc = ref ? await findDoc(ctx, ref) : null;
    const person = await reportRecipient(ctx, doc);
    // The text is for its reader, not for the workspace's history.
    ctx.audit.restrictTo([
      ...new Set([person.id, ctx.actor.ownerId ?? ctx.actor.id]),
    ]);
    const key = reportKey(doc?.id, text);
    const [known] = await openPageCards(ctx.db, person.id, {
      kind: "doc_report",
      key,
    });
    const before = known?.meta as ReportCard | undefined;
    const card: ReportCard = {
      kind: "doc_report",
      key,
      ...(doc
        ? { docId: doc.id, doc: doc.slug, docTitle: doc.title }
        : undefined),
      text: before?.text ?? text,
      looked: allLooked(before?.looked, looked),
      count: (before?.count ?? 0) + 1,
      by: [...new Set([...(before?.by ?? []), ctx.actor.handle])],
    };
    if (known) {
      await ctx.audit.update("inbox_item", known, { meta: card });
      await wakePageCard(ctx.db, known);
    } else {
      if (ctx.actor.kind === "agent") {
        const { agentMaxSuggestionsPerDay: cap } = await getMemorySettings(ctx);
        const [{ total }] = await ctx.db
          .select({ total: count() })
          .from(s.inboxItem)
          .where(
            and(
              gte(s.inboxItem.createdAt, workspaceDayStartUtc(ctx)),
              sql`${s.inboxItem.meta}->>'kind' = 'doc_report'`,
              sql`${s.inboxItem.meta}->'by'->>0 = ${ctx.actor.handle}`,
            ),
          );
        if (total >= cap)
          conflict(
            `Daily report limit reached: ${total} today.`,
            "Put what is still missing into one report tomorrow.",
          );
      }
      await filePageCard(
        ctx,
        person.id,
        card,
        () => `@${ctx.actor.handle}: ${text}`,
      );
    }
    return {
      reported: true as const,
      doc: doc?.slug ?? null,
      recipient: person.handle,
      count: card.count,
      message: known
        ? `@${person.handle} already has this report; it now counts ${card.count}.`
        : `@${person.handle} has it in their Inbox.`,
    };
  },
});

const settings = defineOp({
  name: "inbox.settings",
  mcp: "code-only",
  summary:
    "Show how suggestions for my pages reach me: at once (now) or in the daily digest (daily); pass a value to change it.",
  kind: "write",
  input: z.strictObject({
    suggestions: z.enum(inboxSetting.suggestions.enumValues).optional(),
  }),
  async handler(ctx, { suggestions }) {
    human(ctx);
    // A personal preference: it changes no record, so the history stays quiet.
    if (suggestions)
      await ctx.db
        .insert(inboxSetting)
        .values({ actorId: ctx.actor.id, suggestions })
        .onConflictDoUpdate({
          target: inboxSetting.actorId,
          set: { suggestions },
        });
    return { suggestions: await suggestionDelivery(ctx.db, ctx.actor.id) };
  },
});

export const pageReviewOps = [preview, report, settings] as const;
