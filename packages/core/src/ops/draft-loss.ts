import { inArray, or, type SQLWrapper, sql } from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { textDraft as d } from "../db/schema-ours.ts";
import { conflict } from "../errors.ts";
import { taskLabels, taskName } from "../task-keys.ts";
import { readAgentRules } from "./agent-rules.ts";
import type { RunContext } from "./define.ts";
import type { Deletion } from "./deletion.ts";

const place = { page: s.doc.slug, num: s.task.num, kind: d.kind };
const named = (
  key: (num: number) => string,
  row: {
    page: string | null;
    num: number | null;
    kind: string;
  },
) =>
  row.page ??
  (row.num
    ? key(row.num)
    : row.kind === "rules"
      ? "rules for agents"
      : row.kind);

/** The pages somebody has an open draft of, also one the caller cannot read. */
export async function draftedPages(db: Db) {
  const rows = await asServer(db, async () =>
    db.select({ id: d.docId }).from(d).where(sql`${d.docId} is not null`),
  );
  return rows.flatMap(({ id }) => id ?? []);
}

/** The names or kinds of these records that have an open draft, without a word of it. */
export async function openDrafts(db: Db, ids: string[]) {
  if (!ids.length) return [];
  const rows = await asServer(db, async () =>
    db
      .select(place)
      .from(d)
      .leftJoin(s.doc, sql`${s.doc.id} = ${d.docId}`)
      .leftJoin(s.task, sql`${s.task.id} = ${d.taskId}`)
      .where(
        or(
          inArray(d.docId, ids),
          inArray(d.taskId, ids),
          inArray(d.ideaId, ids),
          inArray(d.assetId, ids),
          inArray(d.contactId, ids),
          inArray(d.routineId, ids),
        ),
      ),
  );
  const key = await taskLabels(
    db,
    rows.map((row) => row.num),
  );
  return rows.map((row) => named(key, row));
}

/** Without a trigram index, skip texts without the fixed route before folding the UUID. */
export const mentionsFile = (body: SQLWrapper, path: string) =>
  sql`strpos(${body}, '/api/v1/files/') > 0 and strpos(lower(${body}), ${path}) > 0`;

/** The drafts the caller may read that use a file. Others: refuseHiddenUse. */
export async function draftsWithFile(db: Db, path: string) {
  const rows = await db
    .select(place)
    .from(d)
    .leftJoin(s.doc, sql`${s.doc.id} = ${d.docId}`)
    .leftJoin(s.task, sql`${s.task.id} = ${d.taskId}`)
    .where(mentionsFile(d.text, path));
  const key = await taskLabels(
    db,
    rows.map((row) => row.num),
  );
  return rows.map((row) => named(key, row));
}

/** The published rules for agents, if they use a file: everyone reads them. */
export async function rulesWithFile(db: Db, path: string) {
  const text = await asServer(db, () => readAgentRules(db));
  return text.toLowerCase().includes(path) ? ["rules for agents"] : [];
}

/**
 * A draft goes with its page or task. The history never holds its text, so
 * that nobody reads it there: undoing the deletion cannot bring it back.
 */
export async function planDraftLoss(
  ctx: RunContext,
  plan: Deletion,
  ids: string[],
) {
  const lost = await openDrafts(ctx.db, ids);
  plan.add("deleted", "draft", lost);
  if (lost.length)
    plan.irreversible(
      `Undo restores the published text only. Unpublished drafts are lost: ${lost.slice(0, 5).join(", ")}${lost.length > 5 ? ` and ${lost.length - 5} more` : ""}.`,
    );
}

/** These transitions consume a shared draft. Reverse only the action so the
 * published text remains the base for any edits made since. */
export function keepPublishedText(op: string, change: s.Change): s.Change {
  const { entity, before, after } = change;
  if (!before || !after) return change;
  if (entity === "asset" && op === "asset.archive") {
    const { notes, textBy, agentWritten } = after;
    return { ...change, before: { ...before, notes, textBy, agentWritten } };
  }
  if (
    entity === "idea" &&
    ["idea.archive", "idea.decide", "idea.promote"].includes(op)
  )
    return { ...change, before: { ...before, notesMd: after.notesMd } };
  if (entity === "task" && (op === "task.status" || op === "task.approve"))
    return { ...change, before: { ...before, body: after.body } };
  return change;
}

/** Undoing a task's creation deletes it without a preview, so this refuses. A page is only archived. */
export async function keepDraftsOnUndo(db: Db, changes: s.Change[]) {
  const notes = changes.filter(
    ({ entity, before }) =>
      !before && ["idea", "asset", "routine"].includes(entity),
  );
  if (
    notes.length &&
    (
      await openDrafts(
        db,
        notes.map(({ id }) => id),
      )
    ).length
  )
    conflict(
      "Undo would delete an unpublished draft. Publish or discard it first.",
    );
  const created = changes.filter(
    ({ entity, before }) => entity === "task" && !before,
  );
  if (!created.length) return;
  const [task] = await asServer(db, () =>
    db
      .select({ num: s.task.num })
      .from(d)
      .innerJoin(s.task, sql`${s.task.id} = ${d.taskId}`)
      .where(
        inArray(
          d.taskId,
          created.map(({ id }) => id),
        ),
      )
      .limit(1),
  );
  if (task)
    conflict(
      `${await taskName(db, task)} has an unpublished draft, which undo would delete.`,
      "Move the task to the trash. Its unpublished draft will stay with it.",
    );
}
