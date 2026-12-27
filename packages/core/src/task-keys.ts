import { eq, sql } from "drizzle-orm";
import { type Db, resultRows } from "./db/index.ts";
import { task } from "./db/schema.ts";
import { validation } from "./errors.ts";

export const taskReference =
  /^(?:([Zz]|[A-Za-z][A-Za-z0-9]{1,9})-)?(\d{1,10})$/;
export const projectKey = /^[A-Z][A-Z0-9]{1,9}-\d{1,10}$/i;

/** Always join the current task under the caller's rights, even for old keys. */
export function taskMatch(ref: string | number) {
  const match = taskReference.exec(String(ref));
  const n = Number(match?.[2]);
  if (!n || n > 2147483647) validation("Use a valid task number, e.g. Z-12.");
  const prefix = match?.[1]?.toUpperCase();
  return !prefix || prefix === "Z"
    ? eq(task.num, n)
    : sql`${task.id} in (select task_id from ours_task_number
        where number = ${n} and ours_claimed(${prefix}, project_id)
          and (ours_project_gone(project_id) or exists (
            select from project p where p.id = ours_task_number.project_id)))`;
}

export async function findTask(db: Db, ref: string | number) {
  const [row] = await db.select().from(task).where(taskMatch(ref));
  return row;
}

/** Search also accepts arbitrary text, including numbers outside the range. */
export async function taskNum(db: Db, ref: string) {
  const match = taskReference.exec(ref);
  const n = Number(match?.[2]);
  if (!n || n > 2147483647) return null;
  return projectKey.test(ref) ? ((await findTask(db, ref))?.num ?? null) : n;
}

type Numbered = { num: number };

export function keyOf(db: Db, row: Numbered): Promise<string | undefined>;
export function keyOf(
  db: Db,
  rows: readonly Numbered[],
): Promise<(string | undefined)[]>;
export async function keyOf(db: Db, input: Numbered | readonly Numbered[]) {
  const rows = "num" in input ? [input] : input;
  if (!rows.length) return [];
  const nums = [...new Set(rows.map((row) => row.num))];
  const found = resultRows<{ num: number; key: string }>(
    await db.execute(sql`
      with wanted as materialized (
        select id, num, project_id from task where num = any(${sql.param(nums)}::int[])
      ), owners as materialized (
        select p.project_id, ours_prefix_owner(p.project_id) as owner_id
        from (select distinct project_id from wanted where project_id is not null) p
      )
      select t.num, coalesce(f.prefix || '-' || n.number, 'Z-' || t.num) as key
      from wanted t left join owners o using (project_id)
      left join ours_project_prefix f on f.project_id = o.owner_id
      left join ours_task_number n on n.project_id = f.project_id and n.task_id = t.id`),
  );
  const keys = new Map(found.map(({ num, key }) => [num, key]));
  return "num" in input
    ? keys.get(input.num)
    : rows.map(({ num }) => keys.get(num));
}

/** Format only known task fields. Never rewrite a person's free text. */
export async function taskLabels(
  db: Db,
  numbers: readonly (number | null | undefined)[],
) {
  const nums = [
    ...new Set(
      numbers.filter(
        (num): num is number =>
          typeof num === "number" &&
          Number.isInteger(num) &&
          num > 0 &&
          num <= 2147483647,
      ),
    ),
  ];
  const keys = await keyOf(
    db,
    nums.map((num) => ({ num })),
  );
  const labels = new Map(nums.map((num, i) => [num, keys[i]]));
  return (num: number) => labels.get(num) ?? `Z-${num}`;
}

export async function taskName(db: Db, row: Numbered) {
  return (await keyOf(db, row)) ?? `Z-${row.num}`;
}

export async function taskNames(db: Db, rows: readonly Numbered[]) {
  const keys = await keyOf(db, rows);
  return rows.map((row, i) => keys[i] ?? `Z-${row.num}`);
}
