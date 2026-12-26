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
