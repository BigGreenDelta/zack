import { and, desc, eq } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";

type Doc = typeof s.doc.$inferSelect;

export function standEntries(db: Db, doc: Doc) {
  return db
    .select({
      id: s.docEntry.id,
      at: s.docEntry.at,
      source: s.docEntry.source,
      text: s.docEntry.text,
    })
    .from(s.docEntry)
    .where(
      and(eq(s.docEntry.docId, doc.id), eq(s.docEntry.reviewState, "accepted")),
    )
    .orderBy(desc(s.docEntry.at))
    .limit(12);
}

export const mergeFace = (doc: Doc) => ({
  slug: doc.slug,
  title: doc.title,
  standMd: doc.standMd,
  agentNotes: doc.agentNotes,
  bodyMd: doc.bodyMd.slice(0, 3000),
});
