import { isDeepStrictEqual } from "node:util";
import { and, desc, eq, gte } from "drizzle-orm";
import type { Db } from "./db/index.ts";
import { type Change, docVersion, event } from "./db/schema.ts";

/** Only guarded browser edits. Other operations, including suggestions,
 * renames of addresses and changes to different task fields, stand alone. */
export function typingInput(op: string, input: Record<string, unknown> | null) {
  if (!input) return false;
  if (op === "task.update")
    return (
      input.expectedBody !== undefined &&
      input.body !== undefined &&
      Object.keys(input).every((key) =>
        ["id", "body", "expectedBody"].includes(key),
      )
    );
  return (
    op === "doc.update" &&
    input.expectedUpdatedAt !== undefined &&
    Object.keys(input).every((key) =>
      ["slug", "title", "bodyMd", "expectedUpdatedAt"].includes(key),
    )
  );
}

/** The newest text revision stays open for ten seconds after a save.
 * The write lock covers both the latest-event check and the updates. The
 * first snapshot remains the undo target. Each save still goes to SSE. */
export async function extendTyping(
  db: Db,
  { at, actorId, op }: Pick<typeof event.$inferInsert, "at" | "actorId" | "op">,
  changes: Change[],
) {
  const [current, version] = changes;
  if (
    !current.before ||
    !current.after ||
    !(
      (current.entity === "task" && changes.length === 1) ||
      (current.entity === "doc" &&
        changes.length === 2 &&
        version.entity === "doc_version" &&
        !version.before)
    )
  )
    return;
  Object.assign(current, { typing: true });
  const [last] = await db
    .select()
    .from(event)
    .where(
      and(
        eq(event.entity, current.entity),
        eq(event.entityId, current.id),
        gte(event.at, new Date(Date.parse(at) - 10000).toISOString()),
      ),
    )
    .orderBy(desc(event.at), desc(event.createdAt), desc(event.id))
    .limit(1);
  if (
    !last ||
    last.actorId !== actorId ||
    last.op !== op ||
    Date.parse(last.at) > Date.parse(at) ||
    !last.changes[0] ||
    !("typing" in last.changes[0]) ||
    !isDeepStrictEqual(last.after, current.before)
  )
    return;

  const combined: Change[] = [{ ...current, before: last.before }];
  if (version) {
    const previous = last.changes[1];
    if (previous?.entity !== "doc_version") return;
    const [updated] = await db
      .update(docVersion)
      .set({
        title: String(current.after.title),
        bodyMd: String(current.after.bodyMd),
        at: String(current.after.updatedAt),
      })
      .where(
        and(eq(docVersion.id, previous.id), eq(docVersion.docId, current.id)),
      )
      .returning();
    if (!updated) return;
    // Only discard the provisional row inserted in this very transaction.
    await db.delete(docVersion).where(eq(docVersion.id, version.id));
    combined.push({ ...previous, after: updated });
  }
  const [revision] = await db
    .update(event)
    .set({ at, after: current.after, changes: combined })
    .where(eq(event.id, last.id))
    .returning();
  return revision;
}
