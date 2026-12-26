import { resolve } from "node:path";
import { sql } from "drizzle-orm";
import { readMigrationFiles } from "drizzle-orm/migrator";
import { type Db, resultRows } from "./index.ts";

/**
 * This fork's own migrations: the folder beside the author's, with its own
 * journal table, so neither numbering ever sees the other. They run right
 * after his. See docs/OURS.md.
 */
export const oursMigrations = (authorFolder: string) => ({
  migrationsFolder: `${resolve(authorFolder)}-ours`,
  migrationsTable: "__drizzle_migrations_ours",
});

// Publish can have applied 0011 without 0010. Drizzle only looks at the
// latest timestamp, so fill this gap under the startup lock before its check.
export async function backfillCommentEdits(db: Db, authorFolder: string) {
  const [table] = resultRows<{ exist: boolean }>(
    await db.execute(
      sql`select to_regclass('drizzle.__drizzle_migrations_ours') is not null as exist`,
    ),
  );
  if (!table.exist) return;
  const files = readMigrationFiles(oursMigrations(authorFolder));
  const edits = files[10];
  const help = files[11];
  if (!edits || !help) return;
  const rows = resultRows<{ hash: string }>(
    await db.execute(sql`select hash from drizzle.__drizzle_migrations_ours
      where hash in (${edits.hash}, ${help.hash})`),
  );
  if (rows.length !== 1 || rows[0].hash !== help.hash) return;
  await db.transaction(async (tx) => {
    for (const statement of edits.sql) await tx.execute(sql.raw(statement));
    await tx.execute(sql`insert into drizzle.__drizzle_migrations_ours (hash, created_at)
      values (${edits.hash}, ${edits.folderMillis})`);
  });
}

/** Whether a start has nothing to migrate, by the rule Drizzle itself uses. */
export async function upToDate(db: Db, authorFolder: string) {
  for (const config of [
    { migrationsFolder: authorFolder, migrationsTable: "__drizzle_migrations" },
    oursMigrations(authorFolder),
  ]) {
    const [table] = resultRows<{ exist: boolean }>(
      await db.execute(
        sql`select to_regclass(${`drizzle.${config.migrationsTable}`}) is not null as exist`,
      ),
    );
    if (!table.exist) return false;
    const [row] = resultRows<{ last: string | null }>(
      await db.execute(
        sql`select max(created_at)::text as last from drizzle.${sql.identifier(config.migrationsTable)}`,
      ),
    );
    if (
      readMigrationFiles(config).some(
        ({ folderMillis }) => folderMillis > Number(row.last ?? -1),
      )
    )
      return false;
  }
  return true;
}
