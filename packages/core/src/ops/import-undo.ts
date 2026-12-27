import { and, eq, inArray, isNull, ne, or, sql } from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import * as s from "../db/schema.ts";
import type { RunContext } from "./define.ts";
import { openDrafts } from "./draft-loss.ts";
import { stamp } from "./fields.ts";

// Undoing an import takes back what that import added and nothing else. A page
// it made goes to the archive only when nobody put anything else on it.

type Doc = typeof s.doc.$inferSelect;
type Event = typeof s.event.$inferSelect;

/** What somebody can write or decide about a page. Confirming, publishing or
 * its place among its neighbours adds nothing to it. */
const content = [
  "title",
  "slug",
  "kind",
  "entityType",
  "standMd",
  "agentNotes",
  "bodyMd",
  "playbook",
  "aliases",
  "fixed",
  "parentId",
  "projectId",
] as const;

const live = ["accepted", "pending"] as const;

/** Whether anything is on this page that did not come with this import. Asked
 * with the server's rights: the caller may not see all that is there. */
export const hasMore = (ctx: RunContext, doc: Doc, importId: string) =>
  asServer(ctx.db, () => more(ctx, doc, importId));

async function more({ db }: RunContext, doc: Doc, importId: string) {
  const creation = JSON.stringify([
    { entity: "doc", id: doc.id, before: null },
  ]);
  const [row] = await db
    .select({
      facts: sql<boolean>`exists (select 1 from ${s.docEntry} f where f.doc_id = ${doc.id}
        and f.review_state in ('accepted', 'pending') and f.import_id is distinct from ${importId})`,
      proposals: sql<boolean>`exists (select 1 from ${s.docSuggestion} g where g.doc_id = ${doc.id}
        and g.resolved_at is null and g.import_id is distinct from ${importId})`,
      subpages: sql<boolean>`exists (select 1 from ${s.doc} c where c.parent_id = ${doc.id}
        and c.archived_at is null)`,
      changes: s.event.changes,
    })
    .from(s.memoryImport)
    // The page's first state is in the entry of its import, or in one of its own.
    .leftJoin(
      s.event,
      and(
        or(
          eq(s.event.id, s.memoryImport.eventId),
          and(
            eq(s.event.entity, "doc"),
            eq(s.event.entityId, doc.id),
            eq(s.event.op, "doc.import"),
          ),
        ),
        sql`${s.event.changes} @> ${creation}::jsonb`,
      ),
    )
    .where(eq(s.memoryImport.id, doc.importId ?? ""))
    .limit(1);
  const first = row?.changes?.find(
    ({ entity, id }) => entity === "doc" && id === doc.id,
  )?.after;
  return (
    !first ||
    row.facts ||
    row.proposals ||
    row.subpages ||
    // A text that came with another import stays with it.
    (doc.importId !== importId && !!doc.standMd) ||
    content.some(
      (key) =>
        JSON.stringify(doc[key] ?? null) !== JSON.stringify(first[key] ?? null),
    ) ||
    (await openDrafts(db, [doc.id])).length > 0
  );
}

/**
 * Archives the pages made by an import that are left empty without this one:
 * its own, and those of another import that had only its facts left. Returns
 * the archived pages and the own ones that stay.
 */
export async function archiveEmptied(
  ctx: RunContext,
  importId: string,
  touched: string[],
) {
  const docs = await ctx.db
    .select()
    .from(s.doc)
    .where(
      and(
        isNull(s.doc.archivedAt),
        or(
          eq(s.doc.importId, importId),
          and(sql`${s.doc.importId} is not null`, inArray(s.doc.id, touched)),
        ),
      ),
    );
  const archived: Doc[] = [];
  const kept: Doc[] = [];
  for (const doc of docs)
    if (await hasMore(ctx, doc, importId)) {
      if (doc.importId === importId) kept.push(doc);
    } else
      archived.push(
        await ctx.audit.update("doc", doc, { archivedAt: stamp(ctx) }),
      );
  return { archived, kept };
}

/** Takes the facts of an import back, from all pages or from one. */
export async function revertFacts(
  ctx: RunContext,
  importId: string,
  docId?: string,
) {
  const entries = await ctx.db
    .select()
    .from(s.docEntry)
    .where(
      and(
        eq(s.docEntry.importId, importId),
        docId ? eq(s.docEntry.docId, docId) : undefined,
        ne(s.docEntry.reviewState, "reverted"),
      ),
    );
  for (const entry of entries)
    await ctx.audit.update("doc_entry", entry, { reviewState: "reverted" });
  return entries;
}

/**
 * Undoing such an undo. The page may have changed hands meanwhile: another
 * undo archived it, or brought it back already.
 */
export async function undoneChanges(ctx: RunContext, event: Event) {
  if (event.op !== "history.revert" || event.changes.length < 2)
    return event.changes;
  const made = event.changes.flatMap(({ entity, id, before, after }) =>
    entity === "doc" &&
    before?.importId &&
    !before.archivedAt &&
    after?.archivedAt
      ? [id]
      : [],
  );
  const back = await ctx.db
    .select({ id: s.doc.id })
    .from(s.doc)
    .where(and(inArray(s.doc.id, made), isNull(s.doc.archivedAt)));
  return event.changes.filter(
    ({ entity, id }) => entity !== "doc" || !back.some((doc) => doc.id === id),
  );
}

/** Facts that are back need their page: one an undo archived comes back too. */
export async function reopenPages(ctx: RunContext, event: Event) {
  if (event.op !== "history.revert") return [];
  const ids = event.changes.flatMap(({ entity, before }) =>
    entity === "doc_entry" &&
    before?.importId &&
    live.some((state) => state === before.reviewState)
      ? [String(before.docId)]
      : [],
  );
  const pages = await ctx.db
    .select()
    .from(s.doc)
    .where(
      and(
        inArray(s.doc.id, ids),
        sql`${s.doc.importId} is not null and ${s.doc.archivedAt} is not null`,
      ),
    );
  const reopened: string[] = [];
  for (const page of pages) {
    // A page somebody archived by hand stays where they put it.
    const [undo] = await asServer(ctx.db, () =>
      ctx.db
        .select({ id: s.event.id })
        .from(s.event)
        .where(
          and(
            eq(s.event.at, page.archivedAt ?? ""),
            eq(s.event.op, "history.revert"),
            sql`${s.event.changes} @> ${JSON.stringify([{ entity: "doc", id: page.id }])}::jsonb`,
          ),
        )
        .limit(1),
    );
    if (!undo) continue;
    await ctx.audit.update("doc", page, { archivedAt: null });
    reopened.push(page.id);
  }
  return reopened;
}

/** The import an entry brought back, when it undid the undo of one. Undoing
 * that is undoing the import again, as things are now. */
export const importAgain = ({ op, changes }: Pick<Event, "op" | "changes">) =>
  op === "history.revert"
    ? changes.find(
        ({ entity, before, after }) =>
          entity === "memory_import" &&
          before?.revertedAt &&
          !after?.revertedAt,
      )?.id
    : undefined;

/** The page of an import an undo brought back from the archive. Whether that
 * is a page somebody took back is for `pageToTakeBack` to say. */
export const pageAgain = ({ op, changes }: Pick<Event, "op" | "changes">) =>
  op === "history.revert"
    ? changes.find(
        ({ entity, before, after }) =>
          entity === "doc" &&
          before?.importId &&
          before.archivedAt &&
          after &&
          !after.archivedAt,
      )?.id
    : undefined;

/** Each entry is undone once. After an undo of the undo, that one is next. */
export async function nextToUndo({ db }: RunContext, id: string) {
  return asServer(db, async () => {
    for (let last = id; ; ) {
      const [undo] = await db
        .select({ id: s.event.id })
        .from(s.event)
        .where(eq(s.event.revertsId, last));
      if (!undo) return last;
      last = undo.id;
    }
  });
}
