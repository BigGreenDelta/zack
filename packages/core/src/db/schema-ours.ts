/**
 * Tables of this fork only; `schema.ts` stays the author's. A table name starts
 * with `ours_`. Import his tables from `./schema.ts` for a reference, but never
 * export them from here: the generator would create them a second time.
 * After a change: `bun run db:generate:ours --name=<what>`, see docs/OURS.md.
 */
import { sql } from "drizzle-orm";
import {
  check,
  index,
  pgTable,
  primaryKey,
  text,
  timestamp,
  uuid,
} from "drizzle-orm/pg-core";
import { actor, apiToken, file } from "./schema.ts";

const time = (name: string) =>
  timestamp(name, { withTimezone: true, mode: "string" });
const level = () => text("level", { enum: ["view", "edit"] }).notNull();

/**
 * Who may see which project. The rules that read these tables are in
 * `acl/install.ts`; limited callers cannot read them.
 */
export const group = pgTable("ours_group", {
  id: uuid("id").defaultRandom().primaryKey(),
  createdAt: time("created_at").notNull().defaultNow(),
  name: text("name").notNull().unique(),
});

export const groupMember = pgTable(
  "ours_group_member",
  {
    groupId: uuid("group_id")
      .notNull()
      .references(() => group.id, { onDelete: "cascade" }),
    actorId: uuid("actor_id")
      .notNull()
      .references(() => actor.id, { onDelete: "cascade" }),
  },
  (t) => [
    primaryKey({ columns: [t.groupId, t.actorId] }),
    index("ours_group_member_actor").on(t.actorId),
  ],
);

/**
 * A project with at least one row here is closed to everyone else. No key to
 * the project: the rule outlives a deleted one, so its history stays closed
 * and undoing the deletion does not open it.
 */
export const groupProject = pgTable(
  "ours_group_project",
  {
    groupId: uuid("group_id")
      .notNull()
      .references(() => group.id, { onDelete: "cascade" }),
    projectId: uuid("project_id").notNull(),
    level: level(),
  },
  (t) => [
    primaryKey({ columns: [t.groupId, t.projectId] }),
    index("ours_group_project_project").on(t.projectId),
    check("ours_group_project_level", sql`${t.level} in ('view', 'edit')`),
  ],
);

/** An agent with a row here has its own projects; without one, its person's. */
export const agentSet = pgTable("ours_agent_set", {
  agentId: uuid("agent_id")
    .primaryKey()
    .references(() => actor.id, { onDelete: "cascade" }),
});

export const agentProject = pgTable(
  "ours_agent_project",
  {
    agentId: uuid("agent_id")
      .notNull()
      .references(() => agentSet.agentId, { onDelete: "cascade" }),
    projectId: uuid("project_id").notNull(),
    level: level(),
  },
  (t) => [
    primaryKey({ columns: [t.agentId, t.projectId] }),
    check("ours_agent_project_level", sql`${t.level} in ('view', 'edit')`),
  ],
);

/** A personal token that may do only what a preset allows. See `acl/tokens.ts`. */
export const tokenLimit = pgTable("ours_token_limit", {
  tokenId: uuid("token_id")
    .primaryKey()
    .references(() => apiToken.id, { onDelete: "cascade" }),
  allowed: text("allowed").notNull(),
  expiresAt: time("expires_at").notNull(),
});

/** Projects deleted for good, filled by a trigger: who may read their history. */
export const deletedProject = pgTable("ours_deleted_project", {
  id: uuid("id").primaryKey(),
  parentId: uuid("parent_id"),
});

/** Rows whose text embeds a file, filled by triggers and at each start. */
export const fileRef = pgTable(
  "ours_file_ref",
  {
    fileId: uuid("file_id")
      .notNull()
      .references(() => file.id, { onDelete: "cascade" }),
    source: text("source").notNull(),
    rowId: uuid("row_id").notNull(),
  },
  (t) => [
    primaryKey({ columns: [t.fileId, t.source, t.rowId] }),
    index("ours_file_ref_row").on(t.rowId),
  ],
);
