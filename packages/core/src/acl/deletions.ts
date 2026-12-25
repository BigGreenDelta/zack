import { sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import { blocked, counted } from "../ops/deletion.ts";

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

/**
 * Some rows outlive the project or asset they belong to: the deletion clears
 * their key. With a closed one they would then be open to everyone, so the
 * deletion is refused and says what to move first. Which rows, the database
 * finds by its foreign keys (`detaching` in install.ts).
 *
 * A preview refuses too: it tries the deletion and takes it back.
 */
export async function keepClosed<T>(
  db: Db,
  operation: { name: string; kind: string },
  input: unknown,
  run: (db: Db, input: unknown, trial: boolean) => Promise<T>,
): Promise<T> {
  const deletes =
    operation.kind === "destructive" || operation.name.endsWith(".delete");
  if (!deletes || process.env.ZACK_ACL === "off") return run(db, input, false);
  const [row] = resultRows<{ before: string | null }>(
    await db.execute(sql`select acl.attached()::text as before`),
  );
  if (!row?.before) return run(db, input, false);
  const { before } = row;
  if ((input as { dryRun?: unknown } | null)?.dryRun === true) {
    let refusal: unknown;
    await db
      .transaction(async (tx) => {
        await run(tx, { ...(input as object), dryRun: false }, true);
        await refuseOpened(tx, before, operation.name).catch((error) => {
          refusal = error;
        });
        throw takenBack;
      })
      // Whatever else stops the deletion, the preview itself reports.
      .catch(() => undefined);
    if (refusal) throw refusal;
    return run(db, input, false);
  }
  const result = await run(db, input, false);
  await refuseOpened(db, before, operation.name);
  return result;
}

async function refuseOpened(db: Db, before: string, name: string) {
  const [row] = resultRows<{ found: string }>(
    await db.execute(
      sql`select acl.detached(${before}::text::jsonb)::text as found`,
    ),
  );
  const found: { kind: string; ref: string | null }[] = JSON.parse(row.found);
  if (!found.length) return;
  const byKind = new Map<string, (string | null)[]>();
  for (const { kind, ref } of found)
    byKind.set(kind, [...(byKind.get(kind) ?? []), ref]);
  blocked(
    `This would open content of a closed project to everyone. Move it to another project or delete it first${
      name === "project.delete" ? ", or move all content with a target" : ""
    }:`,
    [...byKind].map(([kind, refs]) => ({
      ...counted(
        kinds[kind] ?? kind,
        refs.filter((ref) => ref !== null),
      ),
      count: refs.length,
    })),
    [],
  );
}
