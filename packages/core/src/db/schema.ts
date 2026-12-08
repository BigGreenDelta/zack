import { sql } from "drizzle-orm";
import {
  type AnyPgColumn,
  boolean,
  check,
  customType,
  date,
  index,
  integer,
  jsonb,
  pgEnum,
  pgTable,
  primaryKey,
  text,
  timestamp,
  uniqueIndex,
  uuid,
} from "drizzle-orm/pg-core";

const time = (name: string) =>
  timestamp(name, { withTimezone: true, mode: "string" });
const created = () => time("created_at").notNull().defaultNow();
const id = () => uuid("id").defaultRandom().primaryKey();

export const user = pgTable("user", {
  id: text("id").primaryKey(),
  name: text("name").notNull(),
  email: text("email").notNull().unique(),
  emailVerified: boolean("email_verified").notNull().default(false),
  image: text("image"),
  createdAt: timestamp("created_at", { withTimezone: true })
    .notNull()
    .defaultNow(),
  updatedAt: timestamp("updated_at", { withTimezone: true })
    .notNull()
    .defaultNow(),
});
export const session = pgTable(
  "session",
  {
    id: text("id").primaryKey(),
    token: text("token").notNull().unique(),
    userId: text("user_id")
      .notNull()
      .references(() => user.id, { onDelete: "cascade" }),
    expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
    createdAt: timestamp("created_at", { withTimezone: true })
      .notNull()
      .defaultNow(),
    updatedAt: timestamp("updated_at", { withTimezone: true })
      .notNull()
      .defaultNow(),
    ipAddress: text("ip_address"),
    userAgent: text("user_agent"),
  },
  (t) => [index().on(t.userId)],
);
export const account = pgTable(
  "account",
  {
    id: text("id").primaryKey(),
    accountId: text("account_id").notNull(),
    providerId: text("provider_id").notNull(),
    userId: text("user_id")
      .notNull()
      .references(() => user.id, { onDelete: "cascade" }),
    accessToken: text("access_token"),
    refreshToken: text("refresh_token"),
    idToken: text("id_token"),
    accessTokenExpiresAt: timestamp("access_token_expires_at", {
      withTimezone: true,
    }),
    refreshTokenExpiresAt: timestamp("refresh_token_expires_at", {
      withTimezone: true,
    }),
    scope: text("scope"),
    password: text("password"),
    createdAt: timestamp("created_at", { withTimezone: true })
      .notNull()
      .defaultNow(),
    updatedAt: timestamp("updated_at", { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (t) => [index().on(t.userId)],
);
export const verification = pgTable(
  "verification",
  {
    id: text("id").primaryKey(),
    identifier: text("identifier").notNull(),
    value: text("value").notNull(),
    expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
    createdAt: timestamp("created_at", { withTimezone: true })
      .notNull()
      .defaultNow(),
    updatedAt: timestamp("updated_at", { withTimezone: true })
      .notNull()
      .defaultNow(),
  },
  (t) => [index().on(t.identifier)],
);

export const actorKind = pgEnum("actor_kind", ["human", "agent"]);
export const role = pgEnum("role", ["owner", "member"]);
export const tier = pgEnum("project_tier", ["firma", "produkt", "beratung"]);
export const side = pgEnum("project_side", ["sales", "produkt"]);
export const weight = pgEnum("task_weight", ["big", "hard", "easy"]);
export const priority = pgEnum("task_priority", ["low", "mid", "high"]);
export const status = pgEnum("task_status", [
  "draft",
  "backlog",
  "todo",
  "doing",
  "review",
  "done",
  "trash",
]);
export const linkKind = pgEnum("link_kind", ["blocks", "relates"]);
export const commentKind = pgEnum("comment_kind", [
  "comment",
  "blocker",
  "suggestion",
  "answer",
]);
export const inboxKind = pgEnum("inbox_kind", [
  "assigned",
  "draft",
  "expiry",
  "answer",
  "approval",
  "suggestion",
  "mention",
]);
export const via = pgEnum("event_via", [
  "ui",
  "cli",
  "mcp",
  "api",
  "slack",
  "system",
]);
export const entity = pgEnum("event_entity", [
  "task",
  "comment",
  "project",
  "doc",
  "timeline",
  "actor",
  "source",
  "task_link",
  "inbox_item",
  "api_token",
  "file",
  "push_subscription",
  "agent_run",
]);
export const timelineKind = pgEnum("timeline_kind", [
  "meeting",
  "call",
  "mail",
  "slack",
  "commit",
  "milestone",
  "decision",
  "note",
  "done",
]);
export const sourceKind = pgEnum("source_kind", [
  "transcript",
  "slack",
  "mail",
  "manual",
  "voice",
]);
export const sourceStatus = pgEnum("source_status", [
  "processing",
  "ready",
  "failed",
  "untranscribed",
]);

export const actor = pgTable(
  "actor",
  {
    id: id(),
    createdAt: created(),
    kind: actorKind("kind").notNull(),
    handle: text("handle").notNull().unique(),
    name: text("name").notNull(),
    userId: text("user_id")
      .unique()
      .references(() => user.id),
    ownerId: uuid("owner_id").references((): AnyPgColumn => actor.id),
    role: role("role").notNull().default("member"),
    color: text("color"),
    slackUserId: text("slack_user_id").unique(),
    disabledAt: time("disabled_at"),
  },
  (t) => [index().on(t.ownerId)],
);
export const apiToken = pgTable(
  "api_token",
  {
    id: id(),
    createdAt: created(),
    actorId: uuid("actor_id")
      .notNull()
      .references(() => actor.id),
    name: text("name").notNull(),
    prefix: text("prefix").notNull().unique(),
    tokenHash: text("token_hash").notNull(),
    lastUsedAt: time("last_used_at"),
    revokedAt: time("revoked_at"),
  },
  (t) => [index().on(t.actorId)],
);
export const project = pgTable(
  "project",
  {
    id: id(),
    createdAt: created(),
    slug: text("slug").notNull().unique(),
    name: text("name").notNull(),
    tier: tier("tier").notNull(),
    parentId: uuid("parent_id").references((): AnyPgColumn => project.id),
    focus: side("focus"),
    statusText: text("status_text"),
    statusAt: time("status_at"),
    statusBy: uuid("status_by").references(() => actor.id),
    color: text("color"),
    sort: integer("sort").notNull().default(0),
    archivedAt: time("archived_at"),
  },
  (t) => [
    index().on(t.parentId),
    check("project_status_length", sql`length(${t.statusText}) <= 600`),
  ],
);
export const source = pgTable(
  "source",
  {
    id: id(),
    createdAt: created(),
    kind: sourceKind("kind").notNull(),
    title: text("title").notNull(),
    text: text("text").notNull(),
    meta: jsonb("meta").$type<Record<string, unknown>>(),
    occurredAt: time("occurred_at").notNull(),
    projectId: uuid("project_id").references(() => project.id),
    createdBy: uuid("created_by")
      .notNull()
      .references(() => actor.id),
    status: sourceStatus("status").notNull().default("processing"),
    error: text("error"),
    voiceFileId: uuid("voice_file_id")
      .unique()
      .references(() => file.id),
  },
  (t) => [index().on(t.projectId)],
);
export const task = pgTable(
  "task",
  {
    id: id(),
    createdAt: created(),
    num: integer("num").generatedByDefaultAsIdentity().unique().notNull(),
    title: text("title").notNull(),
    body: text("body"),
    projectId: uuid("project_id").references(() => project.id),
    side: side("side"),
    weight: weight("weight").notNull().default("easy"),
    priority: priority("priority").notNull().default("mid"),
    status: status("status").notNull(),
    assigneeId: uuid("assignee_id").references(() => actor.id),
    creatorId: uuid("creator_id")
      .notNull()
      .references(() => actor.id),
    plannedOn: date("planned_on"),
    dueOn: date("due_on"),
    expiresAt: time("expires_at"),
    options: text("options").array(),
    askedBy: uuid("asked_by").references(() => actor.id),
    answer: text("answer"),
    answerBy: uuid("answer_by").references(() => actor.id),
    blocker: text("blocker"),
    tags: text("tags").array().notNull().default(sql`'{}'::text[]`),
    sourceId: uuid("source_id").references(() => source.id),
    approvedBy: uuid("approved_by").references(() => actor.id),
    approvedAt: time("approved_at"),
    doneAt: time("done_at"),
    trashedAt: time("trashed_at"),
    updatedAt: time("updated_at").notNull().defaultNow(),
  },
  (t) => [
    index().on(t.assigneeId, t.status),
    index().on(t.projectId),
    index().on(t.status, t.plannedOn),
    index().on(t.status, t.dueOn),
    index().on(t.status, t.expiresAt),
    index().on(t.sourceId),
    check(
      "task_text_length",
      sql`length(${t.title}) <= 120 and length(${t.body}) <= 800`,
    ),
  ],
);
// Leased execution owned by an agent actor and performed by a local runner.
export const runExecutor = pgEnum("run_executor", ["t3", "claude", "codex"]);
export const runState = pgEnum("run_state", [
  "running",
  "succeeded",
  "blocked",
  "needs_input",
  "cancelled",
  "lost",
]);
export const agentRun = pgTable(
  "agent_run",
  {
    id: id(),
    createdAt: created(),
    taskId: uuid("task_id")
      .notNull()
      .references(() => task.id),
    agentId: uuid("agent_id")
      .notNull()
      .references(() => actor.id),
    scopeEventId: uuid("scope_event_id"),
    runner: text("runner").notNull(),
    executor: runExecutor("executor").notNull(),
    state: runState("state").notNull().default("running"),
    externalRef: text("external_ref"),
    leaseUntil: time("lease_until").notNull(),
    deadline: time("deadline").notNull(),
    cancelRequestedAt: time("cancel_requested_at"),
    endedAt: time("ended_at"),
    summary: text("summary"),
    evidence: text("evidence"),
    branch: text("branch"),
    url: text("url"),
  },
  (t) => [
    index().on(t.taskId, t.createdAt),
    index().on(t.state, t.leaseUntil),
    uniqueIndex("agent_run_one_running_per_task")
      .on(t.taskId)
      .where(sql`${t.state} = 'running'`),
  ],
);
export const taskLink = pgTable(
  "task_link",
  {
    id: id(),
    createdAt: created(),
    fromId: uuid("from_id")
      .notNull()
      .references(() => task.id),
    toId: uuid("to_id")
      .notNull()
      .references(() => task.id),
    kind: linkKind("kind").notNull(),
    createdBy: uuid("created_by")
      .notNull()
      .references(() => actor.id),
  },
  (t) => [
    uniqueIndex().on(t.fromId, t.toId, t.kind),
    index().on(t.toId),
    check("link_distinct_tasks", sql`${t.fromId} <> ${t.toId}`),
  ],
);
export const comment = pgTable(
  "comment",
  {
    id: id(),
    createdAt: created(),
    taskId: uuid("task_id")
      .notNull()
      .references(() => task.id),
    authorId: uuid("author_id")
      .notNull()
      .references(() => actor.id),
    kind: commentKind("kind").notNull().default("comment"),
    body: text("body").notNull(),
    patch: jsonb("patch").$type<{
      title?: string;
      body?: string | null;
      base?: { title?: string; body?: string | null };
    }>(),
    resolvedAt: time("resolved_at"),
    resolvedBy: uuid("resolved_by").references(() => actor.id),
  },
  (t) => [
    index().on(t.taskId, t.createdAt),
    check("comment_length", sql`length(${t.body}) <= 1500`),
  ],
);
export const inboxItem = pgTable(
  "inbox_item",
  {
    id: id(),
    createdAt: created(),
    actorId: uuid("actor_id")
      .notNull()
      .references(() => actor.id),
    kind: inboxKind("kind").notNull(),
    taskId: uuid("task_id").references(() => task.id),
    commentId: uuid("comment_id").references(() => comment.id),
    clearedAt: time("cleared_at"),
    action: text("action"),
  },
  (t) => [
    index().on(t.actorId, t.clearedAt),
    index().on(t.taskId, t.kind, t.clearedAt),
  ],
);
// Web Push browser registrations belong to one human actor.
export const pushSubscription = pgTable(
  "push_subscription",
  {
    id: id(),
    createdAt: created(),
    actorId: uuid("actor_id")
      .notNull()
      .references(() => actor.id, { onDelete: "cascade" }),
    endpoint: text("endpoint").notNull().unique(),
    p256dh: text("p256dh").notNull(),
    auth: text("auth").notNull(),
    device: text("device").notNull(),
  },
  (t) => [index().on(t.actorId)],
);
export type Snapshot = Record<string, unknown>;
export type ChangeEntity = (typeof entity.enumValues)[number] | "doc_version";
export type Change = {
  entity: ChangeEntity;
  id: string;
  before: Snapshot | null;
  after: Snapshot | null;
};
export const event = pgTable(
  "event",
  {
    id: id(),
    createdAt: created(),
    at: time("at").notNull(),
    actorId: uuid("actor_id").references(() => actor.id),
    via: via("via").notNull(),
    op: text("op").notNull(),
    // The actor approved what an agent prepared: the content is not their own words.
    proposed: boolean("proposed").notNull().default(false),
    entity: entity("entity").notNull(),
    entityId: uuid("entity_id").notNull(),
    before: jsonb("before").$type<Snapshot>(),
    after: jsonb("after").$type<Snapshot>(),
    changes: jsonb("changes").$type<Change[]>().notNull(),
    revertsId: uuid("reverts_id")
      .references((): AnyPgColumn => event.id)
      .unique(),
    summary: text("summary").notNull(),
  },
  (t) => [
    index().on(t.entity, t.entityId, t.at),
    index().on(t.actorId, t.at),
    index().on(t.at),
  ],
);
export const doc = pgTable(
  "doc",
  {
    id: id(),
    createdAt: created(),
    slug: text("slug").notNull().unique(),
    title: text("title").notNull(),
    bodyMd: text("body_md").notNull().default(""),
    projectId: uuid("project_id").references(() => project.id),
    parentId: uuid("parent_id").references((): AnyPgColumn => doc.id),
    sort: integer("sort").notNull().default(0),
    createdBy: uuid("created_by")
      .notNull()
      .references(() => actor.id),
    updatedBy: uuid("updated_by")
      .notNull()
      .references(() => actor.id),
    updatedAt: time("updated_at").notNull().defaultNow(),
    archivedAt: time("archived_at"),
  },
  (t) => [index().on(t.parentId), index().on(t.projectId)],
);
export const docVersion = pgTable(
  "doc_version",
  {
    id: id(),
    createdAt: created(),
    docId: uuid("doc_id")
      .notNull()
      .references(() => doc.id),
    title: text("title").notNull(),
    bodyMd: text("body_md").notNull(),
    actorId: uuid("actor_id")
      .notNull()
      .references(() => actor.id),
    at: time("at").notNull(),
  },
  (t) => [index().on(t.docId, t.at)],
);
export const timelineEntry = pgTable(
  "timeline_entry",
  {
    id: id(),
    createdAt: created(),
    projectId: uuid("project_id").references(() => project.id),
    at: time("at").notNull(),
    kind: timelineKind("kind").notNull(),
    level: integer("level").notNull().default(2),
    title: text("title").notNull(),
    body: text("body"),
    sourceId: uuid("source_id").references(() => source.id),
    taskId: uuid("task_id").references(() => task.id),
    actorId: uuid("actor_id")
      .notNull()
      .references(() => actor.id),
  },
  (t) => [
    index().on(t.projectId, t.at),
    index().on(t.taskId),
    check("timeline_level", sql`${t.level} between 1 and 3`),
    check(
      "timeline_text_length",
      sql`length(${t.title}) <= 120 and length(${t.body}) <= 400`,
    ),
  ],
);
const bytes = customType<{ data: Buffer; driverData: Buffer }>({
  dataType: () => "bytea",
  fromDriver: (value) => Buffer.from(value),
});
export const file = pgTable(
  "file",
  {
    id: id(),
    createdAt: created(),
    name: text("name").notNull(),
    mime: text("mime").notNull(),
    size: integer("size").notNull(),
    data: bytes("data").notNull(),
    deletedAt: time("deleted_at"),
    createdBy: uuid("created_by")
      .notNull()
      .references(() => actor.id),
  },
  (t) => [
    check(
      "file_size",
      sql`${t.size} = octet_length(${t.data}) and ${t.size} <= 10485760`,
    ),
  ],
);

export const slackJob = pgTable(
  "slack_job",
  {
    id: text("id").primaryKey(),
    availableAt: time("available_at").notNull().defaultNow(),
    createdAt: created(),
    payload: jsonb("payload").$type<Record<string, unknown>>(),
    taskNum: integer("task_num"),
    attempts: integer("attempts").notNull().default(0),
    // Progress that must survive a restart (stream ts, delivery phase).
    state: jsonb("state").$type<Record<string, unknown>>(),
  },
  (t) => [index().on(t.availableAt).where(sql`${t.payload} is not null`)],
);

// ---- Agent sessions and pending actions (surface-neutral) ----

export type AgentTurnRecord = {
  start: number;
  requesterId: string;
  done?: boolean;
  stopped?: boolean;
  answer?: string;
  cards?: unknown[];
};
export type AgentJournal = {
  turns: Record<string, AgentTurnRecord>;
  // Write tool calls by tool_use id: "started" until the result is stored.
  calls: Record<string, { status: "started" | "done"; result?: string }>;
};
export const agentSession = pgTable("agent_session", {
  id: id(),
  createdAt: created(),
  // Surface key, e.g. slack:<team>:<channel>:<thread_ts>.
  key: text("key").notNull().unique(),
  messages: jsonb("messages")
    .$type<unknown[]>()
    .notNull()
    .default(sql`'[]'::jsonb`),
  journal: jsonb("journal")
    .$type<AgentJournal>()
    .notNull()
    .default(sql`'{"turns":{},"calls":{}}'::jsonb`),
  lockedBy: text("locked_by"),
  lockedAt: time("locked_at"),
  // Fencing token: every run of a turn takes the next value; a write or save
  // with an older value is refused, so a superseded worker can change nothing.
  lease: integer("lease").notNull().default(0),
  stopRequestedAt: time("stop_requested_at"),
  meta: jsonb("meta").$type<Record<string, unknown>>(),
  updatedAt: time("updated_at").notNull().defaultNow(),
});
export const agentAction = pgTable(
  "agent_action",
  {
    id: id(),
    createdAt: created(),
    sessionId: uuid("session_id").references(() => agentSession.id),
    // confirm | propose | undo | draft | inbox
    kind: text("kind").notNull(),
    // Only this human may decide. Null: any mapped human, as themselves.
    actorId: uuid("actor_id").references(() => actor.id),
    op: text("op").notNull(),
    input: jsonb("input").$type<Record<string, unknown>>().notNull(),
    declineOp: text("decline_op"),
    declineInput: jsonb("decline_input").$type<Record<string, unknown>>(),
    label: text("label").notNull(),
    // pending | running | done | declined | failed
    status: text("status").notNull().default("pending"),
    result: text("result"),
    decidedBy: uuid("decided_by").references(() => actor.id),
    decidedAt: time("decided_at"),
    // Surface details, e.g. the inbox item a notification button resolves.
    meta: jsonb("meta").$type<Record<string, unknown>>(),
  },
  (t) => [index().on(t.sessionId)],
);

// One row per write of a turn, inserted in the write's own transaction before
// the operation runs: a second worker conflicts here and returns the stored
// outcome. An authorisation entry can be consumed by one write only.
export const agentReceipt = pgTable(
  "agent_receipt",
  {
    sessionId: uuid("session_id")
      .notNull()
      .references(() => agentSession.id),
    turnId: text("turn_id").notNull(),
    callId: text("call_id").notNull(),
    entry: integer("entry"),
    result: text("result"),
    createdAt: created(),
  },
  (t) => [
    primaryKey({ columns: [t.sessionId, t.callId] }),
    uniqueIndex()
      .on(t.sessionId, t.turnId, t.entry)
      .where(sql`${t.entry} is not null`),
  ],
);

// ---- Slack integration state ----

// Outbox: one row per message Zack intends to post, so retries never post twice.
export const slackPost = pgTable("slack_post", {
  key: text("key").primaryKey(),
  createdAt: created(),
  channel: text("channel").notNull(),
  ts: text("ts"),
});
export const slackMember = pgTable("slack_member", {
  actorId: uuid("actor_id")
    .primaryKey()
    .references(() => actor.id),
  slackUserId: text("slack_user_id").notNull().unique(),
  digest: boolean("digest").notNull().default(false),
  updatedAt: time("updated_at").notNull().defaultNow(),
});
