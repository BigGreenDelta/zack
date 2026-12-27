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
    ? resultRows<{ ref: string; id: string; num: number }>(
        await db.execute(sql`
      with refs as (select * from jsonb_to_recordset(${JSON.stringify(wanted)}::jsonb)
        as r(ref text, prefix text, n int))
      select r.ref, t.id, t.num from refs r join task t on r.prefix = 'Z' and t.num = r.n
      union all
      select r.ref, t.id, t.num from refs r
        join ours_task_number n on n.number = r.n and r.prefix <> 'Z'
        join task t on t.id = n.task_id
      where ours_claimed(r.prefix, n.project_id)
        and (ours_project_gone(n.project_id) or exists (select from project p where p.id = n.project_id))`),
      )
    : [];
  const keys = await keyOf(db, found);
  return new Map(
    found.map(({ ref, id, num }, i) => [
      ref,
      { id, num, key: keys[i] ?? `Z-${num}` },
    ]),
  );
}

export function referencesIn(db: Db, text: string) {
  return visibleReferences(
    db,
    text.replace(/https?:\/\/[^\s<>]+/giu, " ").match(textReference) ?? [],
  );
}
