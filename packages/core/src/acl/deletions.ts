import { sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import { OpError } from "../errors.ts";

const kinds: Record<string, string> = {
  idea: "ideas",
  asset: "assets",
  win: "wins",
  meeting: "meetings",
  meeting_series: "meeting series",
  source: "sources",
  project: "subprojects",
};
const takenBack = new Error("Only tried.");
/** What the caller reads where the database still finds a key (ops/index.ts). */
export const stillNamed = "Other records depend on this change.";

/**
 * Some rows outlive the project or asset they belong to: the deletion clears
 * their key. With a closed one they would then be open to everyone, so the
 * deletion is refused and says what to move first. Which rows, the database
 * finds by its foreign keys (`detaching` in install.ts).
 *
 * A win can hang on two things. Without the deleted one, whoever sees only the
 * other could read it: refused in the same way, for the caller sees it. What
 * the caller does not see is removed instead (unseen.ts).
 *
 * A preview refuses too: it tries the deletion and takes it back.
 */
export async function keepClosed<T>(
  db: Db,
  operation: { name: string; kind: string },
  input: unknown,
  run: (db: Db, input: unknown, trial: boolean) => Promise<T>,
  /** What is asked after every write (rights.ts), here for the trial. */
  settle: (db: Db) => Promise<void>,
): Promise<T> {
  const deletes =
    operation.kind === "destructive" || operation.name.endsWith(".delete");
  if (!deletes || process.env.ZACK_ACL === "off") return run(db, input, false);
  const [row] = resultRows<{ before: string | null }>(
    await db.execute(sql`select acl.attached()::text as before`),
  );
  const wins = await sharedWins(db);
  const check = async (db: Db) => {
    if (row?.before) await refuseOpened(db, row.before, operation.name);
    if (wins) await refuseShown(db, wins, operation.name);
  };
  if ((input as { dryRun?: unknown } | null)?.dryRun === true) {
    let refusal: unknown;
    await db
      .transaction(async (tx) => {
        await run(tx, { ...(input as object), dryRun: false }, true);
        await check(tx)
          .then(() => settle(tx))
          .catch((error) => {
            refusal = error;
          });
        throw takenBack;
      })
      // What the caller does not see and which level is missing, only trying
      // finds. Whatever else stops the deletion, the preview itself reports.
      .catch((error) => {
        const code = (error?.cause ?? error)?.code;
        if (
          code === "23503" ||
          code === "forbidden" ||
          error?.message === stillNamed
        )
          refusal = error;
      });
    if (refusal) throw refusal;
    return run(db, input, false);
  }
  const result = await run(db, input, false);
  await check(db);
  return result;
}

async function refuseOpened(db: Db, before: string, name: string) {
  const [row] = resultRows<{ found: string }>(
    await db.execute(
      sql`select coalesce(acl.detached(${before}::text::jsonb), '[]')::text as found`,
    ),
  );
  refuse(
    "This would open content of a closed project to everyone.",
    JSON.parse(row.found),
    name,
  );
}

/** The wins that hang on more than one thing, and who cannot read them. */
async function sharedWins(db: Db) {
  const [row] = resultRows<{ wins: string | null }>(
    await db.execute(sql`with w as materialized (
        select id, of_ref, contact_id, source_id from win where removed_at is null and num_nonnulls(of_ref, contact_id, source_id) > 1
      ) select jsonb_agg(to_jsonb(w) || jsonb_build_object('who', a.id))::text as wins
        from actor a cross join lateral unnest(acl.out_of_sight(a.id, 'win', array(select id::text from w))) x join w on w.id::text = x
        where exists (select 1 from w) and (a.kind = 'human' or acl.own_set(a.id))`),
  );
  return row?.wins;
}

async function refuseShown(db: Db, wins: string, name: string) {
  const found = resultRows<{ ref: string }>(
    await db.execute(sql`with lost as materialized (
        select was.id::text as id, was.who from jsonb_to_recordset(${wins}::text::jsonb) as was(id uuid, of_ref text, contact_id uuid, source_id uuid, who uuid)
        join win t on t.id = was.id and t.removed_at is null
        where (t.of_ref is null and was.of_ref is not null and was.of_ref not in (
            select 'project:' || slug from project union all select 'asset:' || id from asset union all select 'idea:' || id from idea))
          or (t.contact_id is null and was.contact_id is not null and not exists (select 1 from asset where id = was.contact_id))
          or (t.source_id is null and was.source_id is not null and not exists (select 1 from source where id = was.source_id))
      ), still as materialized (
        select who, acl.out_of_sight(who, 'win', array_agg(id)) as ids from lost group by who
      ) select distinct id as ref from lost join still using (who) where not id = any(ids) order by 1`),
  );
  refuse(
    "This would show content to people who cannot see it now.",
    found.map(({ ref }) => ({ kind: "win", ref })),
    name,
  );
}

function refuse(
  reason: string,
  found: { kind: string; ref: string | null }[],
  name: string,
) {
  if (!found.length) return;
  const byKind = new Map<string, (string | null)[]>();
  for (const { kind, ref } of found)
    byKind.set(kind, [...(byKind.get(kind) ?? []), ref]);
  // In the form of the author's own refusals (ops/deletion.ts), which this
  // file cannot import: the operations load it first.
  const blockers = [...byKind].map(([kind, refs]) => ({
    kind: kinds[kind] ?? kind,
    count: refs.length,
    examples: refs.filter((ref) => ref !== null).slice(0, 5),
  }));
  const list = blockers.map(
    ({ kind, count, examples }) =>
      `${count} ${kind}${examples.length ? ` (${examples.join(", ")})` : ""}`,
  );
  throw new OpError(
    "conflict",
    `${reason} Move it to another project or delete it first${
      name === "project.delete" ? ", or move all content with a target" : ""
    }: ${list.join("; ")}.`,
    undefined,
    { blockers, next: [] },
  );
}
