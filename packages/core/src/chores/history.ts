import { and, eq, inArray, isNull, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { asServer } from "../acl/identity.ts";
import { inPerson } from "../acl/rights.ts";
import { type Db, resultRows, writeTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { chore } from "../db/schema-ours.ts";
import { conflict, forbidden } from "../errors.ts";
import type { OpContext, RunContext } from "../ops/define.ts";
import { nextToUndo } from "../ops/import-undo.ts";
import { revertImportBatch } from "../ops/memory.ts";
import { type ChoreRecord, logChore } from "./log.ts";
import { retryable } from "./retry.ts";

type Event = Pick<
  typeof s.event.$inferSelect,
  "id" | "op" | "entityId" | "after"
>;

export const isChore = (event: Pick<Event, "op">) =>
  event.op.startsWith("chore.");
const recordOf = (event: Pick<Event, "after">) =>
  event.after as unknown as ChoreRecord;

/** A chore that failed before the history told about chores gets its entry
 * late, under its own time, so that somebody finds it and can try again. */
export const logEarlier = (db: Db) =>
  writeTransaction(db, async (tx) => {
    const c = alias(chore, "c");
    const rows = await tx
      .select()
      .from(c)
      .where(sql`c.state = 'failed'
      and (${retryable} or (c.subject->>'kind' = 'file' and
        exists (select 1 from source x where x.id::text = c.subject->>'source')))
      and not exists (select 1 from event e where e.at = c.finished_at
        and e.op = 'chore.failed' and e.after->>'chore' = c.id::text)`);
    for (const row of rows)
      if (row.finishedAt)
        await logChore(tx, row, "failed", new Date(row.finishedAt), row.reason);
  });

/** The name of the chat an entry is about, for the search in the history. */
export const choreTitle = sql<string>`(select x.title from source x
  where x.id = ${s.event.entityId} and ${s.event.op} like 'chore.%')`;

/** Which failed ones this person can start again: the latest result only. */
async function retries(ctx: OpContext, ids: string[]) {
  // The button is for the app, like the retry of a wiki check (ops/chores.ts).
  if (!inPerson(ctx) || (ctx.via !== "ui" && !ctx.app))
    return new Set<string>();
  const rows = await asServer(ctx.db, async () =>
    resultRows<{ id: string }>(
      await ctx.db.execute(sql`
    select e.id from event e join ours_chore c on c.id::text=e.after->>'chore' and c.finished_at=e.at
    where ${inArray(sql`e.id`, ids)} and c.state='failed' and
      ((${ctx.actor.role === "owner"} and ${retryable}) or
       (c.subject->>'kind'='file' and c.subject->>'person'=${ctx.actor.id}))`),
    ),
  );
  return new Set(rows.map((row) => row.id));
}

const batches = (ctx: OpContext, ids: string[]) =>
  ctx.db.select().from(s.memoryImport).where(inArray(s.memoryImport.id, ids));
type Batch = Awaited<ReturnType<typeof batches>>[number];

/** The same people as for the import itself (revertImportBatch). */
const mayUndo = ({ actor }: OpContext, batch: Batch) =>
  !batch.revertedAt &&
  actor.kind === "human" &&
  (actor.role === "owner" || batch.actorId === actor.id);

type Facts = {
  undoable?: boolean;
  reverted?: boolean;
  chore?: Pick<ChoreRecord, "job" | "reason" | "tries"> & {
    failed: boolean;
    title: string | null;
    pages: { slug: string; title: string }[];
    retryId: string | null;
  };
};

/** What a chore's entry shows, with the names this reader may see. */
export async function choreFacts(
  ctx: OpContext,
  events: Event[],
): Promise<(event: Event) => Facts> {
  const { db } = ctx;
  const found = events.filter(isChore);
  if (!found.length) return () => ({});
  const all = (key: "imports" | "pages") =>
    found.flatMap((event) => recordOf(event)[key]);
  const { id, slug, title } = s.doc;
  const live = isNull(s.doc.archivedAt);
  const [titles, checked, filed, imports, again] = await Promise.all([
    db
      .select({ id: s.source.id, title: s.source.title })
      .from(s.source)
      .where(
        inArray(
          s.source.id,
          found.map((event) => event.entityId),
        ),
      ),
    db
      .select({ of: id, slug, title })
      .from(s.doc)
      .where(and(inArray(id, all("pages")), live)),
    db
      .selectDistinct({ of: s.docEntry.importId, slug, title })
      .from(s.docEntry)
      .innerJoin(s.doc, eq(id, s.docEntry.docId))
      .where(and(inArray(s.docEntry.importId, all("imports")), live))
      .orderBy(title),
    batches(ctx, all("imports")),
    retries(
      ctx,
      found.map((event) => event.id),
    ),
  ]);
  const pages = [...checked, ...filed];
  return (event: Event) => {
    if (!isChore(event)) return {};
    const { job, reason, tries, ...record } = recordOf(event);
    const own = imports.filter((batch) => record.imports.includes(batch.id));
    const of = [...record.pages, ...record.imports];
    return {
      undoable: own.some((batch) => mayUndo(ctx, batch)),
      reverted: own.length > 0 && own.every((batch) => batch.revertedAt),
      chore: {
        job,
        failed: event.op === "chore.failed",
        reason,
        tries,
        title: titles.find((row) => row.id === event.entityId)?.title ?? null,
        pages: [
          ...new Map(
            pages
              .filter((page) => of.includes(page.of ?? ""))
              .map(({ slug, title }) => [slug, { slug, title }]),
          ).values(),
        ],
        retryId: again.has(event.id) ? record.chore : null,
      },
    };
  };
}

/** Takes back everything a chore filed, each import with its own entry. */
export async function undoChore(
  ctx: RunContext,
  event: typeof s.event.$inferSelect,
) {
  const open = (await batches(ctx, recordOf(event).imports)).filter(
    (batch) => !batch.revertedAt,
  );
  if (!open.length) conflict("This chore left nothing to undo.");
  if (!open.every((batch) => mayUndo(ctx, batch)))
    forbidden("Only the workspace owner can undo what this chore filed.");
  let id = "";
  for (const batch of open) {
    await revertImportBatch(ctx, batch.id);
    const entry = await ctx.audit.flush(
      "Reverted doc.import.",
      batch.eventId ? await nextToUndo(ctx, batch.eventId) : undefined,
      { entity: "memory_import", id: batch.id },
    );
    if (entry) id = entry.id;
  }
  return { id, revertsId: event.id };
}
