import { sql } from "drizzle-orm";
import { type Db, resultRows } from "./db/index.ts";
import { keyOf, taskReference } from "./task-keys.ts";

// A key in prose is only a candidate. Skip handles, URLs and compound words.
export const textReference =
  /(?<![\p{L}\p{N}_@/#-])(?:Z|[a-z][a-z0-9]{1,9})-\d{1,10}(?![\p{L}\p{N}_-])/giu;

/** Resolve a batch of candidate spellings, including aliases. Join the live
 * task and the numbering project with the reader's rights, as in taskMatch. */
export async function visibleReferences(db: Db, refs: Iterable<string>) {
  const wanted = [
    ...new Set(Array.from(refs, (ref) => ref.toUpperCase())),
  ].flatMap((ref) => {
    const match = taskReference.exec(ref);
    const n = Number(match?.[2]);
    return match?.[1] && n > 0 && n <= 2147483647
      ? [{ ref, prefix: match[1], n }]
      : [];
  });
  const found = wanted.length
    ? resultRows<{ ref: string; id: string; num: number; title: string }>(
        await db.execute(sql`
      with refs as (select * from jsonb_to_recordset(${JSON.stringify(wanted)}::jsonb)
        as r(ref text, prefix text, n int))
      select r.ref, t.id, t.num, t.title from refs r join task t on r.prefix = 'Z' and t.num = r.n
      union all
      select r.ref, t.id, t.num, t.title from refs r
        join ours_task_number n on n.number = r.n and r.prefix <> 'Z'
        join task t on t.id = n.task_id
      where ours_claimed(r.prefix, n.project_id)
        and (ours_project_gone(n.project_id) or exists (select from project p where p.id = n.project_id))`),
      )
    : [];
  const keys = await keyOf(db, found);
  return new Map(
    found.map(({ ref, id, num, title }, i) => [
      ref,
      { id, num, title, key: keys[i] ?? `Z-${num}` },
    ]),
  );
}

function candidates(text: string) {
  return text.replace(/https?:\/\/[^\s<>]+/giu, " ").match(textReference) ?? [];
}

export function referencesIn(db: Db, text: string) {
  return visibleReferences(db, candidates(text));
}

/** Leave the original text available for editing. Only link a spelling the
 * current reader can resolve, even when the author could see more. */
export async function commentReferences<T extends { body: string }>(
  db: Db,
  rows: T[],
) {
  const words = rows.map(({ body }) => new Set(candidates(body)));
  const visible = await visibleReferences(
    db,
    words.flatMap((set) => [...set]),
  );
  return rows.map(
    (
      row,
      i,
    ): T & { taskRefs?: { ref: string; num: number; key: string }[] } => {
      const taskRefs = [...words[i]].flatMap((ref) => {
        const task = visible.get(ref.toUpperCase());
        return task ? [{ ref, num: task.num, key: task.key }] : [];
      });
      return taskRefs.length ? { ...row, taskRefs } : row;
    },
  );
}

/** Extractors may suggest a number or a full task key. Resolve the batch
 * before matching against the open tasks that were shown to the model. */
export async function duplicateNumbers(
  db: Db,
  drafts: { duplicateOf?: string | number | null }[],
) {
  const spelling = (value: string | number | null | undefined) => {
    const ref = String(value ?? "").toUpperCase();
    return /^\d+$/.test(ref) ? `Z-${ref}` : ref;
  };
  const refs = await visibleReferences(
    db,
    drafts.map((d) => spelling(d.duplicateOf)),
  );
  return (value: string | number | null | undefined) =>
    refs.get(spelling(value))?.num;
}
