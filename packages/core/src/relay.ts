import {
  and,
  asc,
  desc,
  eq,
  gt,
  inArray,
  isNull,
  lt,
  max,
  ne,
  notLike,
  or,
  type SQL,
  sql,
} from "drizzle-orm";
import { z } from "zod";
import { mayRead, readFor } from "./acl/recipients.ts";
import {
  actorHandle,
  mentionFallbacks,
  mentionName,
  mentionPattern,
} from "./agent-handles.ts";
import { isAiAuthor } from "./agent-name.ts";
import { queueSignal } from "./agent-signals.ts";
import type { LiveEvent } from "./contract.ts";
import { resultRows } from "./db/index.ts";
import * as s from "./db/schema.ts";
import { forbidden, found, OpError, validation } from "./errors.ts";
import type { Actor, OpContext } from "./ops/define.ts";
import { wakeText } from "./ops/request-text.ts";
import { configuredPush, sendPush } from "./push.ts";
import { keyOf, projectKey, taskLabels, taskNum } from "./task-keys.ts";
import { commentReferences } from "./task-text.ts";

/**
 * The relay: people and agents write to each other through the server.
 * Every client reaches it over an outbound HTTPS connection (REST to send,
 * SSE to listen), so an agent behind NAT, on a VPS or in a container talks
 * to a colleague's agent on another machine without an open port.
 *
 * Channels are canonical strings:
 *   dm:<lower actor id>:<higher actor id>   two actors, private to both
 *   task:<num>                              a task's thread (Z-12)
 *   project:<slug>                          a project's thread (#slug)
 *   room:<slug>                             a shared room (room:team)
 */

export type RelayContext = Pick<
  OpContext,
  | "db"
  | "actor"
  | "bus"
  | "push"
  | "background"
  | "via"
  | "connectionId"
  | "now"
>;

export const relayBodyLimit = 4000;
export const relayPageLimit = 200;
export const defaultRelayChannel = "room:team";
/** Rooms every workspace has, before anyone wrote in them. */
export const starterRooms = ["room:team", "room:agents"] as const;
/** Messages one sender may write per minute: a runaway agent loop stops here. */
export const relayRate = { agent: 30, human: 60 } as const;

export type RelayActor = Pick<Actor, "id" | "handle" | "name" | "kind">;
export type RelayMessage = {
  mentionFallbacks?: string[];
  id: string;
  channel: string;
  body: string;
  createdAt: string;
  replyToId: string | null;
  metadata: Record<string, string>;
  sender: RelayActor;
  recipient: RelayActor | null;
  /** The linked task's number (Z-12), if any. */
  task: number | null;
  taskKey?: string;
  taskRefs?: { ref: string; num: number; key: string }[];
};

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const slug = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const handlePattern = /^[a-z0-9][a-z0-9_.-]{0,79}$/i;
const taskRef = /^(?:z-|task:)\d{1,9}$/i;
// Credentials in chat are replaced, not refused: a pasted log stays sendable.
const credential =
  /-----BEGIN [^-\n]*PRIVATE KEY-----[\s\S]*?(?:-----END [^-\n]*PRIVATE KEY-----|$)|\b(?:Bearer\s+[\w.\-/+=]{12,}|(?:zk_|sk[-_]|rk_live_|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA)[\w-]{12,})|(?:password|passwort|api[ _-]?key|secret|token)\s*[:=]\s*["']?\S{8,}|(?<=:\/\/)[^\s/:@]+:[^\s/@]+(?=@)/gi;

export type ChannelRef =
  | { kind: "dm"; handle: string }
  | { kind: "dm"; ids: [string, string] }
  | { kind: "task"; num: number }
  | { kind: "project"; slug: string }
  | { kind: "room"; slug: string };

/** Reads what a person or agent typed as a target: @leo, Z-12, #web, room:team. */
export function parseChannel(raw: string): ChannelRef {
  const value = raw.trim();
  const lower = value.toLowerCase();
  const handle = /^@(.+)$/.exec(lower)?.[1];
  if (handle && handlePattern.test(handle)) return { kind: "dm", handle };
  const dm = /^dm:([^:]+):([^:]+)$/.exec(lower);
  if (dm && uuid.test(dm[1]) && uuid.test(dm[2]) && dm[1] !== dm[2])
    return { kind: "dm", ids: dm[1] < dm[2] ? [dm[1], dm[2]] : [dm[2], dm[1]] };
  const num = /^(?:z-|task:|#)(\d{1,9})$/.exec(lower)?.[1];
  if (num) return { kind: "task", num: Number(num) };
  const project = /^(?:#|project:)(.+)$/.exec(lower)?.[1];
  if (project && slug.test(project)) return { kind: "project", slug: project };
  const room = /^room:(.+)$/.exec(lower)?.[1] ?? lower;
  if (slug.test(room)) return { kind: "room", slug: room };
  validation(
    `Unknown relay target "${value.slice(0, 80)}".`,
    "Use @handle for a direct message, Z-12 for a task, #project, or room:<name>.",
  );
}

export function dmChannel(a: string, b: string) {
  const [low, high] = a < b ? [a, b] : [b, a];
  return `dm:${low}:${high}`;
}

/** The two actor ids of a DM channel, or null for any other channel. */
export function dmParticipants(channel: string): [string, string] | null {
  const match = /^dm:([0-9a-f-]{36}):([0-9a-f-]{36})$/.exec(channel);
  return match ? [match[1], match[2]] : null;
}

/** A DM is readable only by its two participants; every other channel by everyone. */
export function canSeeChannel(actorId: string, channel: string) {
  const ids = dmParticipants(channel);
  return !ids || ids.includes(actorId);
}

/** SQL for the same rule, on relay_message rows. */
function visibleTo(actorId: string): SQL {
  return or(
    notLike(s.relayMessage.channel, "dm:%"),
    eq(s.relayMessage.senderId, actorId),
    eq(s.relayMessage.recipientId, actorId),
  ) as SQL;
}

export function scrubSecrets(text: string) {
  return text.replace(credential, "[redacted]");
}

function cleanBody(raw: unknown) {
  if (typeof raw !== "string") validation("Write a message body.");
  const body = scrubSecrets(raw.replace(/\r\n?/g, "\n")).trim();
  if (!body) validation("Write a message body.");
  if (body.length > relayBodyLimit)
    validation(
      `Use at most ${relayBodyLimit} characters (received ${body.length}).`,
      "Split it into several messages, or put long text in the wiki and link it.",
    );
  return body;
}

function cleanMetadata(raw: unknown, via: string) {
  const out: Record<string, string> = {};
  if (raw && typeof raw === "object" && !Array.isArray(raw))
    for (const [key, value] of Object.entries(raw).slice(0, 8))
      if (/^[a-z][a-z0-9_]{0,31}$/i.test(key) && typeof value === "string")
        out[key] = scrubSecrets(value).slice(0, 200);
  out.via = via;
  return out;
}

async function actorByHandle(ctx: RelayContext, handle: string) {
  const [row] = await ctx.db
    .select()
    .from(s.actor)
    .where(
      and(
        actorHandle(handle.replace(/^@/, "").toLowerCase()),
        isNull(s.actor.disabledAt),
        isNull(s.actor.removedAt),
      ),
    );
  return row;
}

async function taskByNum(ctx: RelayContext, raw: string | number) {
  const num = await taskNum(ctx.db, String(raw).replace(/^(?:task:|#)/i, ""));
  if (!num)
    validation(`Unknown task "${String(raw).slice(0, 40)}".`, "Use Z-12.");
  const [row] = await ctx.db
    .select({ id: s.task.id, num: s.task.num })
    .from(s.task)
    .where(and(eq(s.task.num, num), ne(s.task.status, "trash")));
  return found(row, `Z-${num}`);
}

export type RelayTarget = {
  channel: string;
  recipient: Actor | null;
  taskId: string | null;
};

/**
 * The canonical channel for a target, checked for this reader: a DM names
 * the reader, a task or project exists. A DM partner who left is refused.
 */
export async function resolveRelayTarget(
  ctx: RelayContext,
  input: { to?: string; channel?: string; task?: string | number },
): Promise<RelayTarget> {
  const linked =
    input.task !== undefined && input.task !== ""
      ? await taskByNum(ctx, input.task)
      : null;
  // A bare word is a handle (jp → @jp), unless it names a task: Z-12 is
  // the task's thread, never a DM to someone called z-12.
  const target = input.to || input.channel;
  const raw = target?.trim() || target;
  if (!raw)
    return {
      channel: linked ? `task:${linked.num}` : defaultRelayChannel,
      recipient: null,
      taskId: linked?.id ?? null,
    };
  const bare = input.to && handlePattern.test(raw) && !taskRef.test(raw);
  if (!input.to && projectKey.test(raw)) {
    const num = await taskNum(ctx.db, raw);
    if (num) {
      const row = await taskByNum(ctx, num);
      return { channel: `task:${row.num}`, recipient: null, taskId: row.id };
    }
    if (raw === raw.toUpperCase())
      throw new OpError(
        "not_found",
        "Task not found.",
        "For a room, use room:<name>.",
      );
  }
  const ref = parseChannel(bare ? `@${raw}` : raw);
  switch (ref.kind) {
    case "dm": {
      let other: Actor;
      if ("handle" in ref) {
        const partner = await actorByHandle(ctx, ref.handle);
        if (!partner && projectKey.test(ref.handle))
          throw new OpError(
            "not_found",
            `@${ref.handle} not found.`,
            "For a task, use channel with the project key or a number like Z-12.",
          );
        other = found(partner, `@${ref.handle}`);
      } else {
        if (!ref.ids.includes(ctx.actor.id))
          forbidden("This conversation is private to its two participants.");
        const otherId = ref.ids[0] === ctx.actor.id ? ref.ids[1] : ref.ids[0];
        const [row] = await ctx.db
          .select()
          .from(s.actor)
          .where(eq(s.actor.id, otherId));
        other = found(row, "Conversation partner");
      }
      if (other.id === ctx.actor.id)
        validation("Write to someone else, or use room:<name> for notes.");
      return {
        channel: dmChannel(ctx.actor.id, other.id),
        recipient: other,
        taskId: linked?.id ?? null,
      };
    }
    case "task": {
      const row = await taskByNum(ctx, ref.num);
      return { channel: `task:${row.num}`, recipient: null, taskId: row.id };
    }
    case "project": {
      const [row] = await ctx.db
        .select({ slug: s.project.slug })
        .from(s.project)
        .where(eq(s.project.slug, ref.slug));
      found(row, `#${ref.slug}`);
      return {
        channel: `project:${ref.slug}`,
        recipient: null,
        taskId: linked?.id ?? null,
      };
    }
    case "room":
      return {
        channel: `room:${ref.slug}`,
        recipient: null,
        taskId: linked?.id ?? null,
      };
  }
}

const sender = {
  id: s.actor.id,
  handle: s.actor.handle,
  name: s.actor.name,
  kind: s.actor.kind,
};

// Both relay indexes store created_at descending, nulls last. The column is
// never null, but Postgres walks an index only for the order it is stored in.
const newestFirst = [
  sql`${s.relayMessage.createdAt} desc nulls last`,
  sql`${s.relayMessage.id} desc nulls last`,
];
const oldestFirst = [
  sql`${s.relayMessage.createdAt} asc nulls first`,
  sql`${s.relayMessage.id} asc nulls first`,
];

function publicMetadata({
  _line: _private,
  ...metadata
}: Record<string, string>) {
  return metadata;
}

async function loadMessages(
  ctx: Pick<RelayContext, "db">,
  where: SQL | undefined,
  order: "asc" | "desc",
  limit: number,
) {
  const recipient = sql<RelayActor | null>`(
    select json_build_object('id', r.id, 'handle', r.handle, 'name', r.name, 'kind', r.kind)
    from ${s.actor} r where r.id = ${s.relayMessage.recipientId}
  )`;
  const rows = await ctx.db
    .select({
      message: s.relayMessage,
      // Preserve the microseconds that order consecutive sends. A JS Date
      // would round the delivered cursor down and replay the same message.
      createdAt: sql<string>`to_char(${s.relayMessage.createdAt} at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')`,
      sender,
      recipient,
      task: s.task.num,
    })
    .from(s.relayMessage)
    .innerJoin(s.actor, eq(s.actor.id, s.relayMessage.senderId))
    .leftJoin(s.task, eq(s.task.id, s.relayMessage.taskId))
    .where(where)
    .orderBy(...(order === "asc" ? oldestFirst : newestFirst))
    .limit(limit);
  const key = await taskLabels(
    ctx.db,
    rows.map((row) => row.task),
  );
  const messages = rows.map(
    ({ message, createdAt, sender, recipient, task }): RelayMessage => ({
      id: message.id,
      channel: message.channel,
      // Older line messages kept the readable text behind a placeholder.
      body:
        message.body === "?" && message.metadata._line
          ? (JSON.parse(message.metadata._line).text ?? message.body)
          : message.body,
      createdAt,
      replyToId: message.replyToId,
      metadata: publicMetadata(message.metadata),
      sender,
      recipient,
      task: task ?? null,
      ...(task &&
        message.channel.startsWith("task:") && { taskKey: key(task) }),
    }),
  );
  return commentReferences(ctx.db, messages);
}

/**
 * One message, if this reader may see it. A null reader skips the check:
 * only for callers that apply canSeeChannel themselves.
 */
export async function readRelayMessage(
  ctx: Pick<RelayContext, "db">,
  viewerId: string | null,
  id: string,
) {
  if (!uuid.test(id)) return null;
  const [row] = await loadMessages(
    ctx,
    and(eq(s.relayMessage.id, id), viewerId ? visibleTo(viewerId) : undefined),
    "asc",
    1,
  );
  return row ?? null;
}

function shortText(body: string, length = 140) {
  const line = body.replace(/\s+/g, " ").trim();
  return line.length > length ? `${line.slice(0, length - 1)}…` : line;
}

/** Where a person lands from a notification: the drawer opens on the channel. */
export const relayPath = (channel: string) =>
  `/#chat=${encodeURIComponent(channel)}`;

// If a cascade deletes the newest row during a clock rollback, keep this
// server's next send ahead of the timestamp already delivered to listeners.
const lastSent = new WeakMap<RelayContext["db"], string>();

export async function sendRelayMessage(
  ctx: RelayContext,
  input: {
    to?: string;
    channel?: string;
    task?: string | number;
    body: unknown;
    replyToId?: string | null;
    metadata?: unknown;
  },
  // Only the line can set this. Generic metadata keys must begin with a letter.
  line?: { payload?: string; hidePreview: boolean },
): Promise<RelayMessage> {
  const body = cleanBody(input.body);
  const target = await resolveRelayTarget(ctx, input);
  if (target.recipient && isAiAuthor(target.recipient))
    found(undefined, "Actor");
  if (
    target.recipient &&
    (target.recipient.disabledAt || target.recipient.removedAt)
  )
    forbidden(`@${target.recipient.handle} is no longer in this workspace.`);
  if (input.replyToId) {
    const parent = await readRelayMessage(ctx, ctx.actor.id, input.replyToId);
    if (!parent || parent.channel !== target.channel)
      validation("Reply to a message of the same conversation.");
  }

  // Who hears about it: the DM partner, or the actors @mentioned in a shared
  // channel (never in a DM, which they cannot read).
  const dm = dmParticipants(target.channel);
  const notified = new Map<string, Actor>();
  if (target.recipient) notified.set(target.recipient.id, target.recipient);
  if (!dm) {
    const handles = [
      ...new Set(
        Array.from(body.matchAll(mentionPattern), (m) => m[1].toLowerCase()),
      ),
    ].slice(0, 10);
    const free = await mentionFallbacks(ctx.db, handles);
    if (handles.length)
      for (const row of await ctx.db
        .select()
        .from(s.actor)
        .where(
          and(
            actorHandle(handles.map((name) => mentionName(name, free))),
            isNull(s.actor.disabledAt),
            isNull(s.actor.removedAt),
          ),
        ))
        if (!isAiAuthor(row)) notified.set(row.id, row);
  }
  notified.delete(ctx.actor.id);
  // Only who can open the conversation, and the task it is about.
  for (const id of notified.keys())
    if (
      !(await mayRead(ctx.db, id, "channel", target.channel)) ||
      (target.taskId && !(await mayRead(ctx.db, id, "task", target.taskId)))
    )
      notified.delete(id);
  const people = [...notified.values()].filter((a) => a.kind === "human");

  const limit = relayRate[ctx.actor.kind];
  // Every sender shares the same replay cursor. Serialize the rate check
  // and insert until commit and stamp after locking (now() predates the
  // lock). Even a clock adjustment cannot move a new row behind a cursor.
  const stored = await ctx.db.transaction(async (tx) => {
    await tx.execute(
      sql`select pg_advisory_xact_lock(hashtext('zack.relay'), 0)`,
    );
    // Only a future timestamp can move the next insert past the DB clock.
    const [{ recent, latest }] = resultRows<{
      recent: number;
      latest: string | null;
    }>(
      await tx.execute(sql`
        select (select count(*)::int from (
                 select 1 from ${s.relayMessage}
                 where sender_id = ${ctx.actor.id}
                   and created_at >= statement_timestamp() - interval '1 minute'
                 limit ${limit}) hits) as recent,
               (select max(created_at)::text from ${s.relayMessage}
                 where created_at >= statement_timestamp()) as latest
      `),
    );
    if (recent >= limit)
      throw new OpError(
        "conflict",
        `Slow down: at most ${limit} messages a minute.`,
        "Wait a minute, or put the rest in one message.",
      );
    const [row] = await tx
      .insert(s.relayMessage)
      .values({
        createdAt: sql`greatest(clock_timestamp(),
          greatest(${latest}::timestamptz, ${lastSent.get(ctx.db) ?? null}::timestamptz)
          + interval '1 microsecond')`,
        channel: target.channel,
        senderId: ctx.actor.id,
        recipientId: target.recipient?.id ?? null,
        taskId: target.taskId,
        body,
        replyToId: input.replyToId ?? null,
        metadata: {
          ...cleanMetadata(input.metadata, ctx.via),
          ...(line?.payload && { _line: line.payload }),
        },
      })
      .returning({
        id: s.relayMessage.id,
        createdAt: s.relayMessage.createdAt,
      });
    // With the message, so a person without push finds it whatever comes next.
    if (people.length)
      await tx
        .insert(s.relayUnread)
        .values(people.map(({ id }) => ({ actorId: id, messageId: row.id })));
    lastSent.set(ctx.db, row.createdAt);
    return row;
  });
  const message = found(
    await readFor(ctx.db, ctx.actor.id, (db) =>
      readRelayMessage({ db }, ctx.actor.id, stored.id),
    ),
    "Message",
  );

  const where = dm
    ? "you directly"
    : message.channel.replace(/^task:/, "Z-").replace(/^project:/, "#");
  const reply = dm ? `@${ctx.actor.handle}` : message.channel;
  const preview = line?.hidePreview ? "" : `: ${shortText(body)}`;
  for (const actor of notified.values()) {
    if (actor.kind === "agent")
      // An agent waiting in `zack wait` or `zack chat listen` wakes now.
      await queueSignal(ctx.db, {
        agentId: actor.id,
        actorId: ctx.actor.id,
        taskId: message.channel.startsWith("task:") ? target.taskId : null,
        kind: dm ? "chat" : "mention",
        message: wakeText(
          `@${ctx.actor.handle} wrote ${where}${preview} · zack chat read ${reply}`,
        ),
      });
    else {
      if (line?.hidePreview) continue;
      const push = ctx.push ?? configuredPush;
      if (!push) continue;
      const label =
        message.task && message.channel.startsWith("task:")
          ? await readFor(ctx.db, actor.id, (db) =>
              keyOf(db, { num: Number(message.task) }),
            )
          : where;
      if (!label) continue;
      const job = sendPush(ctx.db, push, actor.id, {
        title: dm ? `@${ctx.actor.handle}` : `@${ctx.actor.handle} · ${label}`,
        body: shortText(body, 180),
        path: relayPath(message.channel),
        tag: `zack-relay-${message.channel}`,
      }).catch(() => undefined);
      if (ctx.background) ctx.background(job);
      else void job;
    }
  }

  // The relay stream re-reads each message with the reader's visibility, so
  // the event carries only an id. Its audience keeps chat out of the
  // app-wide invalidation stream (/api/v1/stream): a DM reaches only its two
  // participants there, a shared channel only the people it mentions.
  ctx.bus?.publish([
    {
      entity: "relay",
      id: message.id,
      op: "relay.message",
      actorId: ctx.actor.id,
      audience: dm ? [...dm] : people.map(({ id }) => id),
    } satisfies LiveEvent,
  ]);
  return message;
}

export type RelayChannelSummary = {
  channel: string;
  /** For a DM: the other participant. */
  with: RelayActor | null;
  count: number;
  latest: RelayMessage | null;
  /** Messages to this person they have not opened. Absent when there are none. */
  unread?: number;
};

export type RelayDirectoryActor = RelayActor & {
  color: string | null;
  /** Last authenticated request or relay message, as an online hint. */
  lastSeenAt: string | null;
};

/**
 * Whether the conversation can be opened now, as `resolveRelayTarget` decides
 * it: not a trashed or deleted task's, nor a deleted project's. A task that
 * comes back brings its marks along.
 */
const openable = sql`case
  when ${s.relayMessage.channel} like 'task:%' then exists (
    select 1 from ${s.task} t where t.status <> 'trash'
      and t.num = substr(${s.relayMessage.channel}, 6)::int)
  when ${s.relayMessage.channel} like 'project:%' then exists (
    select 1 from ${s.project} p
      where p.slug = substr(${s.relayMessage.channel}, 9))
  else true end`;

/** This person's conversations with unread messages, the newest one first. */
export function listRelayUnread(ctx: Pick<RelayContext, "db" | "actor">) {
  return ctx.db
    .select({
      channel: s.relayMessage.channel,
      count: sql<number>`count(*)::int`,
    })
    .from(s.relayUnread)
    .innerJoin(s.relayMessage, eq(s.relayMessage.id, s.relayUnread.messageId))
    .where(and(eq(s.relayUnread.actorId, ctx.actor.id), openable))
    .groupBy(s.relayMessage.channel)
    .orderBy(desc(max(s.relayMessage.createdAt)));
}

/**
 * The reader has had these messages in view. Only their own marks go; every
 * other message stays unread. Only the reader's own devices hear about it; a
 * sender never learns who read what.
 */
export async function markRelayRead(ctx: RelayContext, messageIds: unknown) {
  if (
    !Array.isArray(messageIds) ||
    !messageIds.length ||
    messageIds.length > relayPageLimit ||
    !messageIds.every((id) => typeof id === "string" && uuid.test(id))
  )
    validation(`Send messageIds: 1 to ${relayPageLimit} message ids.`);
  const read = await ctx.db
    .delete(s.relayUnread)
    .where(
      and(
        eq(s.relayUnread.actorId, ctx.actor.id),
        inArray(s.relayUnread.messageId, messageIds),
      ),
    )
    .returning({ id: s.relayUnread.messageId });
  if (read.length)
    ctx.bus?.publish([
      {
        entity: "relay",
        id: ctx.actor.id,
        op: "relay.read",
        actorId: ctx.actor.id,
        audience: [ctx.actor.id],
      } satisfies LiveEvent,
    ]);
  return { read: read.length };
}

/** The channels this reader can see, newest first, and everyone to write to. */
export async function listRelayChannels(
  ctx: Pick<RelayContext, "db" | "actor">,
) {
  const me = ctx.actor.id;
  const unread = new Map(
    (await listRelayUnread(ctx)).map((c) => [c.channel, c.count]),
  );
  const last = max(s.relayMessage.createdAt);
  const page = ctx.db
    .select({
      channel: s.relayMessage.channel,
      count: sql<number>`count(*)::int`.as("count"),
      last: last.as("last"),
    })
    .from(s.relayMessage)
    .where(visibleTo(me))
    .groupBy(s.relayMessage.channel)
    // An unread conversation keeps its place, however many newer ones exist.
    .orderBy(
      ...(unread.size
        ? [desc(inArray(s.relayMessage.channel, [...unread.keys()]))]
        : []),
      desc(last),
    )
    .limit(100)
    .as("page");
  const counts = await ctx.db.select().from(page).orderBy(desc(page.last));
  const latest = counts.length
    ? await loadMessages(
        ctx,
        // One index probe per channel instead of a sort of every message.
        sql`${s.relayMessage.id} in (
          select (
            select m.id from ${s.relayMessage} m where m.channel = c.channel
            order by m.created_at desc nulls last, m.id desc limit 1
          ) from (values ${sql.join(
            counts.map((c) => sql`(${c.channel})`),
            sql`, `,
          )}) c(channel)
        )`,
        "desc",
        counts.length,
      )
    : [];
  const byChannel = new Map(latest.map((m) => [m.channel, m]));

  // `${s.actor}.id`, not `${s.actor.id}`: a select from one table drops the table
  // name, and the subquery would then compare with its own id.
  const seen = sql<string | null>`greatest(
    (select max(t.last_used_at) from ${s.apiToken} t where t.actor_id = ${s.actor}.id and t.revoked_at is null),
    (select max(c.last_used_at) from ${s.agentConnection} c where c.agent_id = ${s.actor}.id and c.revoked_at is null),
    (select max(m.created_at) from ${s.relayMessage} m where m.sender_id = ${s.actor}.id)
  )`;
  const people = await ctx.db
    .select({ ...sender, color: s.actor.color, lastSeenAt: seen })
    .from(s.actor)
    .where(and(isNull(s.actor.disabledAt), isNull(s.actor.removedAt)))
    .orderBy(asc(s.actor.kind), asc(s.actor.handle));
  const actors: RelayDirectoryActor[] = people.map((a) => ({
    ...a,
    lastSeenAt: a.lastSeenAt ? new Date(a.lastSeenAt).toISOString() : null,
  }));
  const byId = new Map(actors.map((a) => [a.id, a]));

  const channels: RelayChannelSummary[] = counts.map(({ channel, count }) => {
    const ids = dmParticipants(channel);
    const other = ids ? (ids[0] === me ? ids[1] : ids[0]) : null;
    const partner = other ? byId.get(other) : undefined;
    return {
      channel,
      with: partner
        ? {
            id: partner.id,
            handle: partner.handle,
            name: partner.name,
            kind: partner.kind,
          }
        : null,
      count,
      latest: byChannel.get(channel) ?? null,
      ...(unread.has(channel) && { unread: unread.get(channel) }),
    };
  });
  for (const room of starterRooms)
    if (!channels.some((c) => c.channel === room))
      channels.push({ channel: room, with: null, count: 0, latest: null });
  return { me, channels, actors };
}

/**
 * A conversation, oldest first: the latest `limit` messages, or those after
 * `since` (an ISO time or a message id). A DM the reader is not part of is
 * refused, never answered empty. `unread` names every message of the
 * conversation this person has not seen, oldest first, on the page or not.
 */
export async function listRelayMessages(
  ctx: RelayContext,
  input: {
    channel?: string;
    with?: string;
    since?: string;
    before?: string;
    limit?: number;
  },
) {
  const target = await resolveRelayTarget(ctx, {
    to: input.with,
    channel: input.with ? undefined : (input.channel ?? defaultRelayChannel),
  });
  if (!canSeeChannel(ctx.actor.id, target.channel))
    forbidden("This conversation is private to its two participants.");
  const limit = Math.max(
    1,
    Math.min(relayPageLimit, Math.trunc(input.limit ?? 50) || 50),
  );
  const after = input.since ? await relayCursor(ctx, input.since) : null;
  const before = input.before ? await relayCursor(ctx, input.before) : null;
  const where = and(
    eq(s.relayMessage.channel, target.channel),
    visibleTo(ctx.actor.id),
    after ? afterCursor(after) : undefined,
    before ? beforeCursor(before) : undefined,
  );
  // Read before the page: a message that lands in between is on the page then,
  // not an unread one the drawer would look for further back.
  const unread =
    ctx.actor.kind === "human" && !after && !before
      ? await ctx.db
          .select({ id: s.relayMessage.id })
          .from(s.relayUnread)
          .innerJoin(
            s.relayMessage,
            eq(s.relayMessage.id, s.relayUnread.messageId),
          )
          .where(
            and(
              eq(s.relayUnread.actorId, ctx.actor.id),
              eq(s.relayMessage.channel, target.channel),
            ),
          )
          .orderBy(...oldestFirst)
      : [];
  const messages = after
    ? await loadMessages(ctx, where, "asc", limit)
    : (await loadMessages(ctx, where, "desc", limit)).reverse();
  return {
    channel: target.channel,
    messages,
    ...(unread.length && { unread: unread.map(({ id }) => id) }),
  };
}

// Keep the database timestamp as a string for sub-millisecond precision.
export type RelayCursor = { createdAt: string; id: string | null };

const resumeTime = z.iso.datetime();

/** A composite event id survives deletion. Legacy ids still need a lookup. */
async function resolveCursor(
  ctx: Pick<RelayContext, "db">,
  value: string,
): Promise<RelayCursor | undefined> {
  const separator = value.indexOf("|");
  if (separator !== -1) {
    const createdAt = value.slice(0, separator);
    const id = value.slice(separator + 1);
    if (
      !uuid.test(id) ||
      !resumeTime.safeParse(createdAt).success ||
      createdAt.startsWith("0000-")
    )
      validation("Invalid relay resume cursor.");
    // Preserve the microseconds emitted in the SSE frame.
    return { createdAt, id };
  }
  if (uuid.test(value)) {
    const [row] = await ctx.db
      .select({ createdAt: s.relayMessage.createdAt, id: s.relayMessage.id })
      .from(s.relayMessage)
      .where(eq(s.relayMessage.id, value));
    return row;
  }
  const time = Date.parse(value);
  if (Number.isNaN(time))
    validation("Use an ISO time or a message id for since.");
  const createdAt = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{6}Z$/.test(value)
    ? value
    : new Date(time).toISOString();
  return { createdAt, id: null };
}

export async function relayCursor(
  ctx: Pick<RelayContext, "db">,
  value: string,
) {
  return found(await resolveCursor(ctx, value), "Message");
}

// Row comparisons, so the index finds the page instead of filtering for it.
function afterCursor({ createdAt, id }: RelayCursor) {
  return id
    ? sql`(${s.relayMessage.createdAt}, ${s.relayMessage.id}) > (${createdAt}::timestamptz, ${id}::uuid)`
    : gt(s.relayMessage.createdAt, createdAt);
}

/**
 * The id tie-break only applies to a cursor read from a message: an ISO
 * time has no id to compare (and "" is no uuid to Postgres).
 */
function beforeCursor({ createdAt, id }: RelayCursor) {
  return id
    ? sql`(${s.relayMessage.createdAt}, ${s.relayMessage.id}) < (${createdAt}::timestamptz, ${id}::uuid)`
    : lt(s.relayMessage.createdAt, createdAt);
}

/** Start a fresh listener at the committed tail, without replaying history. */
export async function relayTail(
  ctx: Pick<RelayContext, "db" | "actor">,
  lastEventId?: string,
  since?: string,
): Promise<RelayCursor> {
  // A removed sender takes their messages with them. A stale legacy id
  // can still resume from an explicit since, or join the live tail.
  for (const value of [lastEventId, since]) {
    if (!value) continue;
    const cursor = await resolveCursor(ctx, value);
    if (cursor) return cursor;
  }
  const [last] = await ctx.db
    .select({ id: s.relayMessage.id, createdAt: s.relayMessage.createdAt })
    .from(s.relayMessage)
    .where(visibleTo(ctx.actor.id))
    .orderBy(...newestFirst)
    .limit(1);
  return last ?? { createdAt: new Date(0).toISOString(), id: null };
}

/** What a reconnecting listener missed, across every channel it can see. */
export async function relayBacklog(
  ctx: Pick<RelayContext, "db" | "actor">,
  input: {
    since: string | RelayCursor;
    channel?: string | null;
    senderId?: string | null;
    limit?: number;
  },
) {
  const cursor =
    typeof input.since === "string"
      ? await relayTail(ctx, input.since)
      : input.since;
  const messages = await loadMessages(
    ctx,
    and(
      visibleTo(ctx.actor.id),
      afterCursor(cursor),
      input.channel ? eq(s.relayMessage.channel, input.channel) : undefined,
      input.senderId ? eq(s.relayMessage.senderId, input.senderId) : undefined,
    ),
    "asc",
    Math.max(1, Math.min(relayPageLimit, input.limit ?? relayPageLimit)),
  );
  // Only the server knows if another actor owns the spelling with the hyphen.
  const names = messages.map((message) =>
    Array.from(message.body.matchAll(mentionPattern), (m) =>
      m[1].toLowerCase(),
    ),
  );
  const free = await mentionFallbacks(ctx.db, names.flat());
  messages.forEach((message, i) => {
    const fallback = names[i].filter((name) => free.has(name));
    if (fallback.length) message.mentionFallbacks = fallback;
  });
  return messages;
}
