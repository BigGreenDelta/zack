import { resolve } from "node:path";

/**
 * This fork's own migrations: the folder beside the author's, with its own
 * journal table, so neither numbering ever sees the other. They run right
 * after his. See docs/ours.md.
 */
export const oursMigrations = (authorFolder: string) => ({
  migrationsFolder: `${resolve(authorFolder)}-ours`,
  migrationsTable: "__drizzle_migrations_ours",
});
