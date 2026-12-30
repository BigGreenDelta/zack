import { sql } from "drizzle-orm";
import {
  boolean,
  check,
  customType,
  doublePrecision,
  index,
  integer,
  jsonb,
  pgTable,
  primaryKey,
  text,
  timestamp,
  uniqueIndex,
  uuid,
} from "drizzle-orm/pg-core";
import type { LineUsed } from "../line-model.ts";
import type { LineQuestion } from "../line-question.ts";
import {
  actor,
  agentConnection,
  apiToken,
  asset,
  crmContact,
  doc,
  file,
  idea,
  project,
  relayMessage,
  routine,
  task,
} from "./schema.ts";

/**
 * Tables of this fork only; `schema.ts` stays the author's. A table name starts
 * with `ours_`. Import his tables from `./schema.ts` for a reference, but never
 * export them from here: the generator would create them a second time.
 * After a change: `bun run db:generate:ours --name=<what>`, see docs/OURS.md.
 */

const time = (name: string) =>
  timestamp(name, { withTimezone: true, mode: "string" });

export const taskFieldKinds = [
  "text",
  "number",
  "date",
  "choice",
  "checkbox",
] as const;

/** A field people added to the tasks of one project. */
export const taskField = pgTable(
  "ours_task_field",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    createdAt: time("created_at").notNull().defaultNow(),
    projectId: uuid("project_id")
      .notNull()
      .references(() => project.id, { onDelete: "cascade" }),
    name: text("name").notNull(),
    kind: text("kind", { enum: taskFieldKinds }).notNull(),
    sort: integer("sort").notNull().default(0),
    /** The choices in their order; null for every other kind. */
    choices: text("choices").array(),
    archivedAt: time("archived_at"),
  },
  (t) => [
    uniqueIndex("ours_task_field_name").on(t.projectId, sql`lower(${t.name})`),
    check(
      "ours_task_field_kind",
      sql`${t.kind} in ('text', 'number', 'date', 'choice', 'checkbox')`,
    ),
    check(
      "ours_task_field_choices",
      sql`(${t.kind} = 'choice') = (${t.choices} is not null)`,
    ),
  ],
);

/** The choice field used for this project's sections. */
export const projectGrouping = pgTable("ours_project_grouping", {
  id: uuid("id").defaultRandom().primaryKey(),
  projectId: uuid("project_id")
    .notNull()
    .unique()
    .references(() => project.id, { onDelete: "cascade" }),
  fieldId: uuid("field_id")
    .notNull()
    .references(() => taskField.id, { onDelete: "cascade" }),
});

/** One task's value in one field. A field without a value has no row. */
export const taskFieldValue = pgTable(
  "ours_task_field_value",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    createdAt: time("created_at").notNull().defaultNow(),
    taskId: uuid("task_id")
      .notNull()
      .references(() => task.id, { onDelete: "cascade" }),
    fieldId: uuid("field_id")
      .notNull()
      .references(() => taskField.id, { onDelete: "cascade" }),
    /** The value as text: a date as YYYY-MM-DD, a ticked box as "true". */
    value: text("value").notNull(),
    /** The same value of a number field, to compare and sort by. */
    number: doublePrecision("number"),
  },
  (t) => [
    uniqueIndex("ours_task_field_value_once").on(t.taskId, t.fieldId),
    index("ours_task_field_value_field").on(t.fieldId),
  ],
);

/** What these tables are called in the history (`schema.ts` has the author's). */
export const ourEntities = [
  "task_field",
  "task_field_value",
  "project_prefix",
  "project_grouping",
] as const;
export type OurEntity = (typeof ourEntities)[number];
/** Ours can be part of a history entry, never the record it is filed under. */
export const isOurEntity = (entity: string): entity is OurEntity =>
  (ourEntities as readonly string[]).includes(entity);

/** How a person wants their Inbox; no row means the defaults. */
export const inboxSetting = pgTable("ours_inbox_setting", {
  actorId: uuid("actor_id")
    .primaryKey()
    .references(() => actor.id, { onDelete: "cascade" }),
  /** Suggestions for their pages: a card at once, or a line in the daily digest. */
  suggestions: text("suggestions", { enum: ["now", "daily"] })
    .notNull()
    .default("now"),
});

const level = () => text("level", { enum: ["view", "edit"] }).notNull();

/**
 * The built-in group every person is in, without rows in `groupMember`. It is
 * made by migration 0007. A project it has no level in is hidden from it.
 */
export const everyoneId = "00000000-0000-4000-8000-000000000005";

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
 * What a group may do in a project. Who has no row here is kept out; a
 * subproject with no row at all follows its parent. Only Everyone can have
 * "none": it closes a subproject where no group has a level. No key to the project:
 * the rule outlives a deleted one, so its history stays closed and undoing the
 * deletion does not open it.
 */
export const groupProject = pgTable(
  "ours_group_project",
  {
    groupId: uuid("group_id")
      .notNull()
      .references(() => group.id, { onDelete: "cascade" }),
    projectId: uuid("project_id").notNull(),
    level: text("level", { enum: ["none", "view", "edit", "admin"] }).notNull(),
  },
  (t) => [
    primaryKey({ columns: [t.groupId, t.projectId] }),
    index("ours_group_project_project").on(t.projectId),
    check(
      "ours_group_project_level",
      sql`${t.level} in ('view', 'edit') or (${t.level} = 'none' and ${t.groupId} = '${sql.raw(everyoneId)}'::uuid) or (${t.level} = 'admin' and ${t.groupId} <> '${sql.raw(everyoneId)}'::uuid)`,
    ),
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

export const agentRulesId = "00000000-0000-4000-8000-000000000003";
/** The workspace's own rules for agents, one row at most. See `ops/agent-rules.ts`. */
export const agentRules = pgTable(
  "ours_agent_rules",
  {
    id: uuid("id").default(agentRulesId).primaryKey(),
    text: text("text").notNull().default(""),
  },
  (t) => [
    check(
      "ours_agent_rules_singleton",
      sql`${t.id} = '${sql.raw(agentRulesId)}'::uuid`,
    ),
    check("ours_agent_rules_length", sql`char_length(${t.text}) <= 4000`),
  ],
);

export const taskExpiryId = "00000000-0000-4000-8000-000000000006";
/**
 * Whether drafts and backlog tasks end by themselves, one row at most; none
 * means they do. While `never` is on, the trigger `ours_no_expiry` (migration
 * 0032) keeps `task.expires_at` empty. See `ops/task-expiry.ts`.
 */
export const taskExpiry = pgTable(
  "ours_task_expiry",
  {
    id: uuid("id").default(taskExpiryId).primaryKey(),
    never: boolean("never").notNull().default(false),
    /** When tasks last began to expire again: nothing ends sooner than a full period after it. */
    since: time("since"),
  },
  (t) => [
    check(
      "ours_task_expiry_singleton",
      sql`${t.id} = '${sql.raw(taskExpiryId)}'::uuid`,
    ),
  ],
);

export const lineId = "00000000-0000-4000-8000-000000000004";
/**
 * The credential of the Telegram bot, one row at most: only its hash, and the
 * name the bot gave itself. See `line/`.
 */
export const line = pgTable(
  "ours_line",
  {
    id: uuid("id").default(lineId).primaryKey(),
    tokenHash: text("token_hash").notNull(),
    madeAt: time("made_at").notNull(),
    bot: text("bot"),
    seenAt: time("seen_at"),
  },
  (t) => [
    check("ours_line_singleton", sql`${t.id} = '${sql.raw(lineId)}'::uuid`),
  ],
);

/**
 * A private chat or an owned group. Only private chats use the delivery place.
 */
export const telegramLink = pgTable(
  "ours_telegram_link",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    linkedAt: time("linked_at").notNull(),
    kind: text("kind").notNull().default("private"),
    chatId: text("chat_id").notNull(),
    actorId: uuid("actor_id")
      .notNull()
      .references(() => actor.id, { onDelete: "cascade" }),
    name: text("name").notNull(),
    username: text("username"),
    /** Null means the first listener in private and no agent in a group. */
    agentId: uuid("agent_id").references(() => actor.id, {
      onDelete: "set null",
    }),
    wakeFrom: text("wake_from").notNull().default("08:00"),
    wakeTo: text("wake_to").notNull().default("22:00"),
    /** Time of the morning list; null: none. */
    morning: text("morning").default("08:30"),
    timeZone: text("time_zone"),
    placeAt: time("place_at").notNull(),
    placeId: uuid("place_id").notNull(),
  },
  (t) => [
    uniqueIndex("ours_telegram_link_chat").on(t.kind, t.chatId),
    uniqueIndex("ours_telegram_link_actor")
      .on(t.actorId)
      .where(sql`${t.kind} = 'private'`),
  ],
);

/** A group turn never enters the relay. Delivery leaves just a receipt. */
export const lineWork = pgTable(
  "ours_line_work",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    createdAt: time("created_at").notNull().default(sql`clock_timestamp()`),
    expiresAt: time("expires_at")
      .notNull()
      .default(sql`clock_timestamp() + interval '24 hours'`),
    kind: text("kind", { enum: ["group", "job"] }).notNull(),
    linkId: uuid("link_id")
      .notNull()
      .references(() => telegramLink.id, { onDelete: "cascade" }),
    fromLinkId: uuid("from_link_id").references(() => telegramLink.id, {
      onDelete: "cascade",
    }),
    agentId: uuid("agent_id")
      .notNull()
      .references(() => actor.id, { onDelete: "cascade" }),
    thread: text("thread"),
    ref: text("ref"),
    key: text("key").notNull(),
    // A receipt keeps no words. Only the original link can answer it.
    questionOpen: boolean("question_open").notNull().default(false),
    replyTo: uuid("reply_to"),
    // The running turn this message was offered to. Cleared if it came too late.
    addTo: uuid("add_to"),
    // The sender's own conversation in this topic, not the shared one.
    own: boolean("own").notNull().default(false),
    // The turn was cut short. Its asker can continue it once.
    resume: boolean("resume").notNull().default(false),
    // Counts only, until the bot has the answer.
    used: jsonb("used").$type<LineUsed>(),
    input: jsonb("input").$type<{
      source?: "schedule" | "webhook";
      prompt?: string;
      text?: string;
      context?: { link: string; text: string }[];
      files?: string[];
      quiet?: true;
    }>(),
    answer:
      jsonb("answer").$type<
        {
          text: string;
          format?: "md";
          files?: string[];
          question?: LineQuestion;
        }[]
      >(),
    doneAt: time("done_at"),
  },
  (t) => [
    uniqueIndex("ours_line_work_key").on(t.linkId, t.key),
    index("ours_line_work_expiry").on(t.expiresAt),
    index("ours_line_work_sender").on(t.fromLinkId, t.createdAt),
    index("ours_line_work_agent").on(t.agentId, t.createdAt),
    check(
      "ours_line_work_source",
      sql`${t.kind} = 'job' or
      (${t.kind} = 'group' and ${t.fromLinkId} is not null and ${t.ref} is not null)`,
    ),
    check(
      "ours_line_work_content",
      sql`(${t.doneAt} is null and ${t.input} is not null) or
      (${t.doneAt} is not null and ${t.input} is null and ${t.answer} is null)`,
    ),
  ],
);

const lineBytes = customType<{ data: Buffer; driverData: Uint8Array }>({
  dataType: () => "bytea",
  fromDriver: (value) =>
    Buffer.isBuffer(value)
      ? value
      : Buffer.from(value.buffer, value.byteOffset, value.byteLength),
});

/** Private to a link and one agent. A staged part has no message yet. */
export const lineFile = pgTable(
  "ours_line_file",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    linkId: uuid("link_id")
      .notNull()
      .references(() => telegramLink.id, { onDelete: "cascade" }),
    agentId: uuid("agent_id")
      .notNull()
      .references(() => actor.id, { onDelete: "cascade" }),
    direction: text("direction", { enum: ["in", "out"] }).notNull(),
    ref: text("ref").notNull(),
    part: text("part").notNull(),
    // An incoming group upload precedes work/send. Unlink drops it even then.
    sourceId: uuid("source_id").references(() => telegramLink.id, {
      onDelete: "cascade",
    }),
    workId: uuid("work_id").references(() => lineWork.id, {
      onDelete: "cascade",
    }),
    messageId: uuid("message_id").references(() => relayMessage.id, {
      onDelete: "cascade",
    }),
    name: text("name").notNull(),
    mime: text("mime").notNull(),
    kind: text("kind", { enum: ["photo", "document"] }).notNull(),
    size: integer("size").notNull(),
    data: lineBytes("data").notNull(),
    caption: text("caption").notNull().default(""),
    forwarded: boolean("forwarded").notNull().default(false),
    expiresAt: time("expires_at").notNull(),
  },
  (t) => [
    uniqueIndex("ours_line_file_part").on(t.linkId, t.direction, t.ref, t.part),
    index("ours_line_file_work").on(t.workId),
    index("ours_line_file_message").on(t.messageId),
    index("ours_line_file_expiry").on(t.expiresAt),
    check("ours_line_file_kind", sql`${t.kind} in ('photo', 'document')`),
    check(
      "ours_line_file_size",
      sql`${t.size} = octet_length(${t.data}) and
        ((${t.direction} = 'in' and ${t.size} between 1 and 20971520) or
         (${t.direction} = 'out' and ${t.size} between 1 and 52428800))`,
    ),
  ],
);

/** The open link code of a member, one at most; gone once used. */
export const telegramCode = pgTable("ours_telegram_code", {
  actorId: uuid("actor_id")
    .primaryKey()
    .references(() => actor.id, { onDelete: "cascade" }),
  codeHash: text("code_hash").notNull().unique(),
  timeZone: text("time_zone"),
  expiresAt: time("expires_at").notNull(),
});

/** An agent that ran `zack line`, and the last message its listener took. */
export const lineAgent = pgTable("ours_line_agent", {
  agentId: uuid("agent_id")
    .primaryKey()
    .references(() => actor.id, { onDelete: "cascade" }),
  firstAt: time("first_at").notNull(),
  placeAt: time("place_at").notNull(),
  placeId: uuid("place_id").notNull(),
});

/** One open draft per text. Real keys make a draft follow moves and deletion. */
export const textDraft = pgTable(
  "ours_text_draft",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    kind: text("kind", {
      enum: ["page", "rules", "task", "idea", "contact", "asset", "routine"],
    }).notNull(),
    docId: uuid("doc_id")
      .unique()
      .references(() => doc.id, { onDelete: "cascade" }),
    rulesId: uuid("rules_id")
      .unique()
      .references(() => agentRules.id, { onDelete: "cascade" }),
    taskId: uuid("task_id")
      .unique()
      .references(() => task.id, { onDelete: "cascade" }),
    ideaId: uuid("idea_id")
      .unique()
      .references(() => idea.id, { onDelete: "cascade" }),
    contactId: uuid("contact_id")
      .unique()
      .references(() => crmContact.id, { onDelete: "cascade" }),
    assetId: uuid("asset_id")
      .unique()
      .references(() => asset.id, { onDelete: "cascade" }),
    routineId: uuid("routine_id")
      .unique()
      .references(() => routine.id, { onDelete: "cascade" }),
    text: text("text").notNull(),
    base: text("base").notNull(),
    revision: uuid("revision").notNull().defaultRandom(),
    since: time("since").notNull(),
    changedAt: time("changed_at").notNull(),
    changedBy: uuid("changed_by").references(() => actor.id, {
      onDelete: "set null",
    }),
    contributors: uuid("contributors").array().notNull(),
    helpFor: uuid("help_for").array().notNull().default(sql`'{}'::uuid[]`),
    helpUntil: jsonb("help_until")
      .$type<Record<string, string>>()
      .notNull()
      .default({}),
    clash: boolean("clash").notNull().default(false),
    firstPublication: boolean("first_publication").notNull().default(false),
    remindedAt: time("reminded_at"),
  },
  (t) => [
    check(
      "ours_text_draft_target",
      sql`
      num_nonnulls(${t.docId}, ${t.rulesId}, ${t.taskId}, ${t.ideaId}, ${t.contactId}, ${t.assetId}, ${t.routineId}) = 1 and
      ((${t.kind} = 'page' and ${t.docId} is not null) or
       (${t.kind} = 'rules' and ${t.rulesId} is not null) or
       (${t.kind} = 'task' and ${t.taskId} is not null) or
       (${t.kind} = 'idea' and ${t.ideaId} is not null) or
       (${t.kind} = 'contact' and ${t.contactId} is not null) or
       (${t.kind} = 'asset' and ${t.assetId} is not null) or
       (${t.kind} = 'routine' and ${t.routineId} is not null))`,
    ),
  ],
);

/** Only an agent's own person can opt it into shared work. */
export const choreAgent = pgTable("ours_chore_agent", {
  agentId: uuid("agent_id")
    .primaryKey()
    .references(() => actor.id, { onDelete: "cascade" }),
  enabled: boolean("enabled").notNull().default(false),
  seenAt: time("seen_at"),
  connectionId: uuid("connection_id"),
  pauseUntil: time("pause_until"),
  /** How many chores it runs at the same time (ai.chore_switch). */
  atOnce: integer("at_once").notNull().default(1),
});

/** A null project covers the workspace. A deleted scope never becomes wider. */
export const chorePick = pgTable(
  "ours_chore_pick",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    agentId: uuid("agent_id")
      .notNull()
      .references(() => actor.id, { onDelete: "cascade" }),
    projectId: uuid("project_id").references(() => project.id, {
      onDelete: "cascade",
    }),
    position: integer("position").notNull(),
  },
  (t) => [
    uniqueIndex("ours_chore_scope").on(
      t.agentId,
      sql`coalesce(${t.projectId}, '00000000-0000-0000-0000-000000000000'::uuid)`,
    ),
  ],
);

export const chore = pgTable(
  "ours_chore",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    createdAt: time("created_at").notNull().defaultNow(),
    job: text("job").$type<import("../ai/jobs.ts").AiJob>().notNull(),
    subject: jsonb("subject")
      .$type<import("../chores/types.ts").Subject>()
      .notNull(),
    projects: uuid("projects").array().notNull(),
    request: jsonb("request").$type<import("../chores/types.ts").RequestData>(),
    state: text("state", {
      enum: [
        "waiting",
        "leased",
        "provider",
        "answered",
        "done",
        "failed",
        "obsolete",
      ],
    })
      .notNull()
      .default("waiting"),
    agentId: uuid("agent_id").references(() => actor.id, {
      onDelete: "set null",
    }),
    leaseId: uuid("lease_id").unique(),
    leaseEnd: time("lease_end"),
    attempts: integer("attempts").notNull().default(0),
    retried: boolean("retried").notNull().default(false),
    reason: text("reason", {
      enum: ["format", "program", "timeout", "changed", "access", "cap"],
    }),
    urgent: boolean("urgent").notNull().default(false),
    retryOf: uuid("retry_of"),
    finishedAt: time("finished_at"),
    answer: jsonb("answer"),
  },
  (t) => [
    index("ours_chore_leases").on(t.agentId).where(sql`${t.state} = 'leased'`),
    // A source is filed once, whatever became of the chore.
    uniqueIndex("ours_chore_one_source")
      .on(sql`(${t.subject}->>'source')`)
      .where(sql`${t.subject}->>'kind' = 'file'`),
    index("ours_chore_state").on(t.state, t.createdAt),
  ],
);

export const choreAccess = pgTable(
  "ours_chore_access",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    agentId: uuid("agent_id")
      .notNull()
      .references(() => actor.id, { onDelete: "cascade" }),
    personId: uuid("person_id")
      .notNull()
      .references(() => actor.id, { onDelete: "cascade" }),
    projectId: uuid("project_id").references(() => project.id, {
      onDelete: "cascade",
    }),
    kind: text("kind", { enum: ["enable", "view", "work"] }).notNull(),
    // No scope asks only for the switch. An empty list means Everything.
    scope: uuid("scope").array(),
    state: text("state", {
      enum: ["requested", "allowed", "declined", "cancelled"],
    })
      .notNull()
      .default("requested"),
    cardId: uuid("card_id").notNull(),
    createdAt: time("created_at").notNull().defaultNow(),
  },
  (t) => [
    uniqueIndex("ours_chore_one_request")
      .on(t.agentId)
      .where(sql`${t.state} = 'requested'`),
  ],
);

/** The current setting. Its history and access level belong to the project. */
export const projectPrefix = pgTable(
  "ours_project_prefix",
  {
    id: uuid("id").defaultRandom().primaryKey(),
    createdAt: time("created_at").notNull().defaultNow(),
    projectId: uuid("project_id")
      .notNull()
      .unique()
      .references(() => project.id, { onDelete: "cascade" }),
    prefix: text("prefix").notNull(),
  },
  (t) => [
    check(
      "ours_prefix_format",
      sql`${t.prefix} collate "C" ~ '^[A-Z][A-Z0-9]{1,9}$'`,
    ),
  ],
);

// Permanent reservations deliberately outlive both records, even on hard
// delete. Undo restores the same UUIDs and therefore the same numbers.
export const prefixClaim = pgTable("ours_prefix_claim", {
  prefix: text("prefix").primaryKey(),
  projectId: uuid("project_id").notNull(),
});

export const taskNumber = pgTable(
  "ours_task_number",
  {
    projectId: uuid("project_id").notNull(),
    taskId: uuid("task_id").notNull(),
    number: integer("number").notNull(),
  },
  (t) => [
    primaryKey({ columns: [t.projectId, t.taskId] }),
    uniqueIndex("ours_number_once").on(t.projectId, t.number),
  ],
);

/** Keep the reservation even if an unused agent is hard-deleted. */
export const agentAlias = pgTable("ours_agent_alias", {
  handle: text("handle").primaryKey(),
  agentId: uuid("agent_id").notNull(),
  ownerId: uuid("owner_id"),
});

/** Last CLI version seen on a request authenticated by this sign-in. */
export const connectionCli = pgTable("ours_connection_cli", {
  connectionId: uuid("connection_id")
    .primaryKey()
    .references(() => agentConnection.id, { onDelete: "cascade" }),
  version: text("version").notNull(),
});

/** A person's label never changes the OAuth client or its machine address. */
export const signInName = pgTable("ours_sign_in_name", {
  connectionId: uuid("connection_id")
    .primaryKey()
    .references(() => agentConnection.id, { onDelete: "cascade" }),
  name: text("name").notNull(),
});
