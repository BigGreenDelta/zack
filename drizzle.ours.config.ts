import { defineConfig } from "drizzle-kit";

// This fork's own tables only; drizzle.config.ts is the author's.
export default defineConfig({
  schema: "./packages/core/src/db/schema-ours.ts",
  out: "./packages/core/src/db/migrations-ours",
  dialect: "postgresql",
});
