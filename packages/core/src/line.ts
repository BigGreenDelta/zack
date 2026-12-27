import { createHash, randomBytes, timingSafeEqual } from "node:crypto";
import { t } from "@zack/i18n";
import { and, asc, eq, inArray, isNull, or, type SQL, sql } from "drizzle-orm";
import { z } from "zod";
import { readFor } from "./acl/recipients.ts";
import { agentIdFor } from "./agent-handles.ts";
import type { LiveEvent } from "./contract.ts";
import { type Db, writeTransaction } from "./db/index.ts";
import * as s from "./db/schema.ts";
import * as ours from "./db/schema-ours.ts";
import { OpError } from "./errors.ts";
import { Audit, EventBus } from "./events.ts";
import type { LineFileSet } from "./file-limit.ts";
import { languageOfActor } from "./language.ts";
import type { AgentFeed, Forward } from "./line-events.ts";
import {
  type LineFileDescriptor,
  LineFileError,
  lineFileMetadata,
} from "./line-files.ts";
import {
  type LinePick,
  type LineUsed,
  linePick,
  lineUsed,
} from "./line-model.ts";
import { type LineQuestion, lineQuestion } from "./line-question.ts";
import type { WorkFeed, WorkForward } from "./line-work-events.ts";
import type { AddResult } from "./line-work-join.ts";
import type { Actor, OpContext } from "./ops/define.ts";
import {
  dmChannel,
  markRelayRead,
  relayBodyLimit,
  scrubSecrets,
  sendRelayMessage,
} from "./relay.ts";
import { timezone } from "./time/calendar.ts";

/**
 * The Telegram line: a member's chat with a bot, carried to the member's own
 * agent and back. This file is the only one that knows both our tables and
 * the author's relay (cards are in line-cards.ts); the routes are in `apps/web/src/server/line.server.ts`.
 *
 * Two rules hold here and not in the bot: a member's message reaches only an
 * agent of theirs, and an agent reaches only its own person.
 */

export const lineReasons = {
  credential: ["unauthorized", 401],
  sign_in: ["unauthorized", 401],
  not_linked: ["forbidden", 403],
  not_agent: ["forbidden", 403],
  read_only: ["forbidden", 403],
  not_yours: ["forbidden", 403],
  refused: ["forbidden", 403],
  code: ["not_found", 404],
  unknown: ["not_found", 404],
  no_agent: ["conflict", 409],
  drafts_off: ["conflict", 409],
  listening: ["conflict", 409],
  files_unavailable: ["conflict", 409],
  files_off: ["conflict", 409],
  file_size: ["validation", 413],
  file_expired: ["not_found", 410],
  slow_down: ["conflict", 409],
  settled: ["conflict", 409],
  input: ["validation", 422],
  internal: ["internal", 500],
} as const;
export type LineReason = keyof typeof lineReasons;

/** A refusal with a word the bot and the listener decide by. */
export class LineError extends OpError {
  constructor(
    public reason: LineReason,
    message: string,
    hint?: string,
  ) {
    super(lineReasons[reason][0], message, hint);
  }
}

export type LineContext = {
  db: Db;
  bus?: EventBus;
  now: Date;
  push?: OpContext["push"];
  background?: OpContext["background"];
};
type Link = typeof ours.telegramLink.$inferSelect;
const privateChat = eq(ours.telegramLink.kind, "private");
const privateOf = (id: string) =>
  and(privateChat, eq(ours.telegramLink.actorId, id));
/** A linked chat and the member it belongs to. */
export type Linked = { link: Link; member: Actor };
export type Chat = { kind: "private"; id: string };
export const chatOf = ({ chatId }: Link): Chat => ({
  kind: "private",
  id: chatId,
});

/** How long a listener may take to confirm a message before it counts as away. */
export const lineTiming = {
  awayMs: 10_000,
  /**
   * After a start of the server every listener has to find its way back: one
   * attempt that hangs (10 s) and its longest pause (12 s, `lineTimings` in the
   * CLI). Until then nobody is called offline who was not back yet.
   */
  returnMs: 25_000,
  startedAt: Date.now(),
};
export const codeMinutes = 10;
/** A repeated call with the same `ref` gets the first result for this long. */
const repeatDays = 2;
/** What a message is stored with as `via`; no other caller can set it. */
export const fromTelegram = "telegram";
export const fromListener = "line";

const hashOf = (text: string) => createHash("sha256").update(text).digest();
const hex = (text: string) => hashOf(text).toString("hex");

// ------------------------------------------------------------ the credential

const credentialPattern = /^zl_[A-Za-z0-9_-]{43}$/;

/**
 * Makes the credential, or replaces it. Whoever had the old one could name
 * another bot and connect an account of their own, so everything made with it
 * ends too: the bot's name, open codes and every link. Call it in a transaction.
 */
export async function makeLineCredential(db: Db, now: Date) {
  const credential = `zl_${randomBytes(32).toString("base64url")}`;
  const values = {
    tokenHash: hex(credential),
    madeAt: now.toISOString(),
    bot: null,
    seenAt: null,
  };
  await db
    .insert(ours.line)
    .values(values)
    .onConflictDoUpdate({ target: ours.line.id, set: values });
  await db.delete(ours.telegramCode);
  const gone = await db
    .delete(ours.telegramLink)
    .returning({ actorId: ours.telegramLink.actorId });
  return { credential, disconnected: gone.map(({ actorId }) => actorId) };
}

export async function readLine(db: Db) {
  const [row] = await db.select().from(ours.line);
  return row;
}

export async function isLineCredential(db: Db, credential: string) {
  if (!credentialPattern.test(credential)) return false;
  const row = await readLine(db);
  return (
    !!row &&
    timingSafeEqual(hashOf(credential), Buffer.from(row.tokenHash, "hex"))
  );
}

export const noCredential = () =>
  new LineError(
    "credential",
    "The credential of the Telegram line is missing, wrong or replaced.",
    "A workspace owner makes a new one in Zack under Settings.",
  );

/**
 * The bot is there; with `bot`, under this name. Bound to the credential in
 * the same statement: this may wait here while another one replaces it.
 */
export async function lineSeen(
  ctx: LineContext,
  credential: string,
  bot?: string,
) {
  const seen = await ctx.db
    .update(ours.line)
    .set({ seenAt: ctx.now.toISOString(), ...(bot && { bot }) })
    .where(eq(ours.line.tokenHash, hex(credential)))
    .returning({ id: ours.line.id });
  if (!seen.length) throw noCredential();
}

// ----------------------------------------------------- who is connected now

export type DraftStream = {
  valid: (db: Db) => Promise<boolean>;
  send: (name: "work" | "workStop" | "workAnswer", data: unknown) => void;
};

type Open = {
  drafts?: DraftStream;
  prompts?: boolean;
  live?: boolean;
  approvals?: boolean;
  workFiles?: boolean;
  workQuestions?: boolean;
  workStopCard?: boolean;
  workJobs?: boolean;
  workAdd?: boolean;
  workTalk?: boolean;
  events?: boolean;
  files?: boolean;
  instance: string;
  close: (replaced?: boolean) => void;
};
/** Open streams on this server: one per agent, one bot. */
export const lineOpen: {
  bot?: Open & {
    forward?: Forward;
    progress?: WorkForward;
    groups?: () => void;
    answer?: (run: string) => void;
    added?: (run: string, to: string, result: AddResult) => void;
  };
  agents: Map<
    string,
    Open & {
      feed?: AgentFeed;
      threads?: boolean;
      work?: {
        files?: boolean;
        questions?: boolean;
        jobs?: boolean;
        adds?: boolean;
        talk?: boolean;
        events?: WorkFeed;
        valid: (db: Db) => Promise<boolean>;
        notify: (run: string) => void;
      };
    }
  >;
  /** Agents that were connected since the start of this server. */
  returned: Set<string>;
  /** Last disconnect by agent id or "bot". Zero for a text-only peer. */
  fileClosed: Map<string, number>;
} = { agents: new Map(), returned: new Set(), fileClosed: new Map() };
/** How much time an agent still has to come back after a start. */
const returning = (agentId: string) =>
  lineOpen.returned.has(agentId)
    ? 0
    : Math.max(0, lineTiming.startedAt + lineTiming.returnMs - Date.now());

/**
 * Live events of the line. One about a message is for the bot's stream alone
 * (nobody in its audience); one about a link also refreshes its member's apps.
 */
const tell = (
  bus: EventBus | undefined,
  op: "line.taken" | "line.away" | "line.link" | "line.agent",
  member: string,
  id = member,
) =>
  bus?.publish([
    {
      entity: "line",
      id,
      op,
      actorId: member,
      audience: op === "line.taken" || op === "line.away" ? [] : [member],
    },
  ]);

// ------------------------------------------------------------------- agents

const active = and(isNull(s.actor.disabledAt), isNull(s.actor.removedAt));

export type LineAgent = Pick<Actor, "id" | "handle" | "name"> & {
  firstAt: string | null;
};
/** A member's own agents; those that listened come first, the oldest before. */
export function ownAgents(db: Db, memberId: string): Promise<LineAgent[]> {
  return db
    .select({
      id: s.actor.id,
      handle: s.actor.handle,
      name: s.actor.name,
      firstAt: ours.lineAgent.firstAt,
    })
    .from(s.actor)
    .leftJoin(ours.lineAgent, eq(ours.lineAgent.agentId, s.actor.id))
    .where(
      and(eq(s.actor.kind, "agent"), eq(s.actor.ownerId, memberId), active),
    )
    .orderBy(
      sql`${ours.lineAgent.firstAt} asc nulls last`,
      asc(s.actor.handle),
    );
}

/** Who answers: the chosen agent, else the first one that listened. */
export const answering = (agents: LineAgent[], chosen: string | null) =>
  agents.find((agent) => agent.id === chosen && agent.firstAt) ??
  agents.find((agent) => agent.firstAt);

const brief = ({ handle, name }: LineAgent) => ({ handle, name });

/** Connected, and nothing has waited for it longer than a moment. */
export async function isOnline(db: Db, agentId: string, memberId: string) {
  if (!lineOpen.agents.has(agentId)) return false;
  const [place] = await db
    .select()
    .from(ours.lineAgent)
    .where(eq(ours.lineAgent.agentId, agentId));
  if (!place) return false;
  const [oldest] = await direct(db, {
    to: agentId,
    from: [memberId],
    after: placeOf(place),
    // A revoked turn is never sent again, so it cannot hold up the listener.
    filter: sql`(${s.relayMessage.metadata}->>'via' is distinct from ${fromTelegram}
      or exists (select from ${ours.telegramLink} where ${ours.telegramLink.actorId} = ${memberId}
        and ${privateChat} and ${ours.telegramLink.id}::text = ${s.relayMessage.metadata}->>'link'))`,
    limit: 1,
  });
  return (
    !oldest || Date.now() - Date.parse(oldest.createdAt) < lineTiming.awayMs
  );
}

export const agentChoices = async (
  db: Db,
  memberId: string,
  chosen: string | null,
) => {
  const agents = await ownAgents(db, memberId);
  const current = answering(agents, chosen);
  return Promise.all(
    agents.map(async (agent) => ({
      id: agent.id,
      info: {
        ...brief(agent),
        online: await isOnline(db, agent.id, memberId),
        chosen: agent.id === current?.id,
        listened: !!agent.firstAt,
      },
    })),
  );
};

export const listAgents = async (
  db: Db,
  memberId: string,
  chosen: string | null,
) => (await agentChoices(db, memberId, chosen)).map(({ info }) => info);

// ----------------------------------------------------------------- messages

/** A place in a conversation: everything up to it is confirmed. */
export type Place = { at: string; id: string };
export type LineProjection = {
  prompts?: boolean;
  live?: boolean;
  events?: boolean;
  threads?: boolean;
  files: boolean;
  enabled: boolean;
  linkId?: string | null;
  now?: Date;
};
export const placeOf = (row: { placeAt: string; placeId: string }): Place => ({
  at: row.placeAt,
  id: row.placeId,
});
/** Now, after every message there is. */
const here = {
  placeAt: sql`clock_timestamp()`,
  placeId: "ffffffff-ffff-ffff-ffff-ffffffffffff",
};
const pageSize = 200;

const messageFields = {
  channel: s.relayMessage.channel,
  id: s.relayMessage.id,
  body: s.relayMessage.body,
  // With its microseconds: the place in the conversation depends on them.
  createdAt: sql<string>`to_char(${s.relayMessage.createdAt} at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')`,
  senderId: s.relayMessage.senderId,
  recipientId: s.relayMessage.recipientId,
  replyToId: s.relayMessage.replyToId,
  metadata: s.relayMessage.metadata,
};
type Message = {
  channel: string;
  id: string;
  body: string;
  createdAt: string;
  senderId: string;
  recipientId: string | null;
  replyToId: string | null;
  metadata: Record<string, string>;
};

/** Direct messages from some to one, oldest first. */
async function direct(
  db: Db,
  {
    to,
    from,
    after,
    upTo,
    filter,
    limit = pageSize,
  }: {
    to: string;
    from: string[];
    after: Place;
    upTo?: Place;
    filter?: SQL;
    limit?: number;
  },
): Promise<Message[]> {
  if (!from.length) return [];
  const at = sql`(${s.relayMessage.createdAt}, ${s.relayMessage.id})`;
  return db
    .select(messageFields)
    .from(s.relayMessage)
    .where(
      and(
        eq(s.relayMessage.recipientId, to),
        inArray(s.relayMessage.senderId, from),
        filter,
        sql`${at} > (${after.at}::timestamptz, ${after.id}::uuid)`,
        upTo && sql`${at} <= (${upTo.at}::timestamptz, ${upTo.id}::uuid)`,
      ),
    )
    .orderBy(asc(s.relayMessage.createdAt), asc(s.relayMessage.id))
    .limit(limit);
}

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
export async function messageById(db: Db, id: string) {
  if (!uuid.test(id)) return undefined;
  const [row] = await db
    .select(messageFields)
    .from(s.relayMessage)
    .where(eq(s.relayMessage.id, id));
  return row as Message | undefined;
}

/** One after the other per key, so a repeated call finds the first one's row. */
const turns = new Map<string, Promise<unknown>>();
export async function inTurn<T>(
  key: string,
  run: () => Promise<T>,
): Promise<T> {
  const turn = (turns.get(key) ?? Promise.resolve())
    .catch(() => undefined)
    .then(run);
  turns.set(key, turn);
  try {
    return await turn;
  } finally {
    if (turns.get(key) === turn) turns.delete(key);
  }
}

/** What this sender stored for the same `ref` before. */
export async function repeated(
  ctx: LineContext,
  senderId: string,
  marks: Record<string, string>,
  recipientId?: string,
  // A question or pick can still be waiting for its receipt days later.
  anyAge = marks.ref.startsWith("pick."),
) {
  const since = new Date(+ctx.now - repeatDays * 86_400_000).toISOString();
  const [row] = await ctx.db
    .select(messageFields)
    .from(s.relayMessage)
    .where(
      and(
        eq(s.relayMessage.senderId, senderId),
        recipientId ? eq(s.relayMessage.recipientId, recipientId) : undefined,
        anyAge
          ? undefined
          : sql`${s.relayMessage.createdAt} > ${since}::timestamptz`,
        sql`${s.relayMessage.metadata} @> ${JSON.stringify(marks)}::text::jsonb`,
      ),
    )
    .limit(1);
  return row as Message | undefined;
}

// Private line data shares the DM's transaction, visibility and replay cursor.
function content(
  row: Message,
  showNames = false,
): {
  text: string;
  excerpt?: string;
  ownCommand?: true;
  question?: LineQuestion;
  used?: LineUsed;
  set?: LineFileSet;
} {
  const data = row.metadata._line && JSON.parse(row.metadata._line);
  // A reply can quote this notice on a later, text-only connection.
  if (!data || (data.private && !showNames)) return { text: row.body };
  return data;
}

/** Stores a message in the author's relay, in the words of this door. */
export async function store(
  ctx: LineContext,
  from: Actor,
  to: string,
  via: string,
  input: LinePick & {
    text: string;
    excerpt?: string;
    ownCommand?: true;
    ref: string;
    link?: string;
    replyTo?: string;
    parts?: string;
    thread?: string | null;
    question?: LineQuestion;
    silent?: boolean;
    set?: LineFileSet;
    size?: number;
    placeholder?: string;
    used?: LineUsed;
    resume?: boolean;
    format?: "md";
  },
) {
  try {
    const text = scrubSecrets(input.text).slice(0, relayBodyLimit);
    const payload =
      input.question ||
      input.used ||
      input.set ||
      input.placeholder ||
      input.excerpt ||
      input.ownCommand
        ? JSON.stringify(
            {
              text,
              excerpt: input.excerpt,
              ownCommand: input.ownCommand,
              question: input.question,
              used: input.used,
              set: input.set,
              size: input.size,
              private: input.placeholder ? true : undefined,
            },
            (_, value) =>
              typeof value === "string" ? scrubSecrets(value) : value,
          )
        : undefined;
    return await sendRelayMessage(
      { ...ctx, actor: from, via: via as OpContext["via"] },
      {
        channel: dmChannel(from.id, to),
        body: input.placeholder ?? text,
        replyToId: input.replyTo,
        metadata: {
          ref: input.ref,
          ...(input.link && { link: input.link }),
          ...(input.parts && { files: "1", parts: input.parts }),
          ...(input.thread && { thread: input.thread }),
          ...(input.model && { model: input.model }),
          ...(input.effort && { effort: input.effort }),
          ...(input.format && { format: input.format }),
          ...(input.resume && { resume: "1" }),
        },
      },
      {
        payload,
        hidePreview:
          !!input.silent ||
          (via === fromTelegram && input.ref.startsWith("pick.")),
      },
    );
  } catch (error) {
    if (error instanceof OpError && /^Slow down/.test(error.message))
      throw new LineError("slow_down", error.message, error.hint);
    throw error;
  }
}

const ref = z.string().regex(/^[A-Za-z0-9_.:-]{1,64}$/);
const messageId = z.string().regex(uuid);
const messageText = z
  .string()
  .max(relayBodyLimit)
  .refine((text) => text.trim() !== "", "Write a text.");

export const excerptInput = {
  excerpt: z
    .string()
    .min(1)
    .max(1024)
    .regex(/^[^\p{Cs}]*$/u)
    .optional(),
  excerptRef: z
    .string()
    .regex(/^[1-9]\d{0,19}$/)
    .optional(),
};

export const sendInput = z.object({
  ...excerptInput,
  ownCommand: z.literal(true).optional(),
  ...linePick,
  ref,
  thread: z
    .string()
    .regex(/^[1-9][0-9]{0,18}$/)
    .nullish(),
  text: messageText,
  replyTo: messageId.optional(),
  agent: z.string().max(80).optional(),
});
/** Resolve the original pair by id, even after a rename or a settings change. */
export async function replyAgent(
  db: Db,
  link: Link,
  agents: LineAgent[],
  id: string,
) {
  const parent = await messageById(db, id);
  if (!parent) return;
  const member = link.actorId;
  const other =
    parent.recipientId === member
      ? parent.senderId
      : parent.senderId === member
        ? parent.recipientId
        : undefined;
  if (
    !other ||
    parent.channel !== dmChannel(member, other) ||
    !onLink(parent, link.id)
  )
    return;
  return agents.find((agent) => agent.id === other);
}

function onLink({ metadata }: Message, linkId?: string | null) {
  if (metadata.via === fromTelegram)
    return !!linkId && metadata.link === linkId;
  return (
    metadata.via !== fromListener || !metadata.link || metadata.link === linkId
  );
}

export async function reachable(db: Db, agentId: string, memberId: string) {
  return (await isOnline(db, agentId, memberId)) || returning(agentId) > 0;
}

export function lineReceipt(
  ctx: LineContext,
  memberId: string,
  agent: LineAgent,
  id: string,
  redacted: boolean,
  online: boolean,
) {
  if (online) watchTaken(ctx, memberId, agent.id, id);
  return { id, agent: brief(agent), online, redacted };
}

/** Telegram verifies the selection against the rendered message. Check the
 * source here too: an answer inherits its topic from the original request. */
export async function selectedExcerpt(
  ctx: LineContext,
  link: Link,
  agent: string,
  input: {
    thread?: string | null;
    replyTo?: string;
    excerpt?: string;
    excerptRef?: string;
  },
) {
  if (!lineOpen.bot?.prompts || !input.excerpt || !input.thread) return;
  const source = input.replyTo
    ? await messageById(ctx.db, input.replyTo)
    : input.excerptRef
      ? await repeated(
          ctx,
          link.actorId,
          { via: fromTelegram, link: link.id, ref: input.excerptRef },
          agent,
          true,
        )
      : undefined;
  if (!source || !onLink(source, link.id)) return;
  const original =
    source.metadata.via === fromListener && source.replyToId
      ? await messageById(ctx.db, source.replyToId)
      : source;
  if (
    original &&
    original.senderId === link.actorId &&
    original.recipientId === agent &&
    onLink(original, link.id) &&
    telegramThread(original) === input.thread
  )
    return input.excerpt;
}

/** From the member's chat to one of their own agents. */
export function sendToAgent(
  ctx: LineContext,
  { link, member }: Linked,
  input: z.output<typeof sendInput>,
) {
  return inTurn(member.id, async () => {
    const agents = await ownAgents(ctx.db, member.id);
    const redacted =
      scrubSecrets(input.text) !== input.text ||
      !!(input.excerpt && scrubSecrets(input.excerpt) !== input.excerpt);
    const before = await repeated(ctx, member.id, {
      via: fromTelegram,
      link: link.id,
      ref: input.ref,
    });
    const same = agents.find(({ id }) => id === before?.recipientId);
    if (before) {
      if (!same || before.metadata.files)
        throw new LineError("unknown", "Message not found.");
      return lineReceipt(
        ctx,
        member.id,
        same,
        before.id,
        redacted,
        await reachable(ctx.db, same.id, member.id),
      );
    }

    let agent: LineAgent | undefined;
    if (input.replyTo) {
      agent = await replyAgent(ctx.db, link, agents, input.replyTo);
      if (!agent)
        throw new LineError(
          "not_yours",
          "The message this replies to is not from an agent of yours.",
        );
    } else if (input.agent) {
      const handle = input.agent.replace(/^@/, "").toLowerCase();
      const id = await agentIdFor(ctx.db, handle);
      agent = agents.find((one) => one.id === id);
      if (!agent)
        throw new LineError("not_yours", "This is not an agent of yours.");
    } else agent = answering(agents, link.agentId);
    if (!agent?.firstAt)
      throw new LineError(
        "no_agent",
        "None of your agents listens yet.",
        "Run zack line on the machine where your agent lives.",
      );
    const { id: agentId } = agent;
    // A slow write must not count against the listener's time to take it.
    const online = await reachable(ctx.db, agentId, member.id);
    const { id } = await whileLinked(ctx, link, async (ctx) =>
      store(ctx, member, agentId, fromTelegram, {
        excerpt: await selectedExcerpt(ctx, link, agentId, input),
        ...(lineOpen.bot?.prompts &&
          input.ownCommand &&
          !input.replyTo &&
          !input.excerpt &&
          !input.excerptRef &&
          /^[1-9]\d{0,19}$/.test(input.ref) &&
          input.text.startsWith("/") && { ownCommand: true }),
        text: input.text,
        ref: input.ref,
        thread: input.thread,
        model: input.model,
        effort: input.effort,
        link: link.id,
        replyTo: input.replyTo,
      }),
    );
    return lineReceipt(ctx, member.id, agent, id, redacted, online);
  });
}

/** Messages with a timer; a repeated `send` starts no second one. */
const watched = new Set<string>();
/** Says `away` if the listener does not take this message in time. */
function watchTaken(
  { db, bus }: LineContext,
  memberId: string,
  agentId: string,
  id: string,
) {
  if (watched.has(id)) return;
  watched.add(id);
  const timer = setTimeout(
    () => {
      watched.delete(id);
      void isTaken(db, agentId, id)
        .then((taken) => !taken && tell(bus, "line.away", memberId, id))
        .catch(() => undefined);
    },
    Math.max(lineTiming.awayMs, returning(agentId)),
  );
  timer.unref?.();
}

async function isTaken(db: Db, agentId: string, id: string) {
  const [row] = await db
    .select({
      taken: sql<boolean>`(${s.relayMessage.createdAt}, ${s.relayMessage.id}) <= (${ours.lineAgent.placeAt}, ${ours.lineAgent.placeId})`,
    })
    .from(s.relayMessage)
    .innerJoin(ours.lineAgent, eq(ours.lineAgent.agentId, agentId))
    .where(eq(s.relayMessage.id, id));
  // A message that is gone waits for nobody.
  return row?.taken ?? true;
}

export const answerInput = z.object({
  used: lineUsed.optional(),
  // Never echo a rejected key, label or value in a validation error.
  question: z
    .custom<LineQuestion>((value) => lineQuestion.safeParse(value).success)
    .optional(),
  ref,
  format: z.literal("md").optional(),
  resume: z.boolean().optional(),
  text: messageText,
  replyTo: messageId.optional(),
});
/** From an agent to its own person. There is no other recipient. */
export function sendToPerson(
  ctx: LineContext,
  { agent, person }: Listener,
  input: z.output<typeof answerInput>,
) {
  return inTurn(agent.id, async () => {
    const [link] = await ctx.db
      .select()
      .from(ours.telegramLink)
      .where(privateOf(person.id));
    const parent = input.replyTo
      ? await messageById(ctx.db, input.replyTo)
      : undefined;
    if (
      (input.question || input.used) &&
      (parent?.metadata.via !== fromTelegram ||
        parent.senderId !== person.id ||
        parent.recipientId !== agent.id)
    )
      throw new LineError("unknown", "Message not found.");
    if (parent && !onLink(parent, link?.id))
      throw new LineError("unknown", "Message not found.");
    const before = await repeated(
      ctx,
      agent.id,
      { via: fromListener, ref: input.ref },
      person.id,
      !!input.question,
    );
    if (before && (!onLink(before, link?.id) || before.metadata.files))
      throw new LineError("unknown", "Message not found.");
    const { id, createdAt } =
      before ??
      (await store(ctx, agent, person.id, fromListener, {
        text: input.text,
        ref: input.ref,
        // Never push a question. Telegram delivers ordinary answers while online.
        silent: !!input.question || !!(link && lineOpen.bot),
        question: input.question,
        used: input.used,
        resume: input.resume,
        format: input.format,
        replyTo: input.replyTo,
        link: parent?.metadata.via === fromTelegram ? link?.id : undefined,
      }));
    return { id, linked: !!link, ...(input.question && { at: createdAt }) };
  });
}

// --------------------------------------------------------- the bot's stream

/** What an agent of theirs wrote to a member after `after`, for the chat. */
export async function forMember(
  db: Db,
  { link, member }: Linked,
  after: Place,
  options?: LineProjection,
) {
  const agents = await ownAgents(db, member.id);
  const listened = agents.filter(({ firstAt }) => firstAt);
  const current = answering(agents, link.agentId);
  const byId = new Map(agents.map((agent) => [agent.id, agent]));
  const { rows, parents } = await readFor(db, member.id, async (db) => {
    const rows = await direct(db, {
      to: member.id,
      from: [...byId.keys()],
      after,
    });
    return { rows, parents: await repliedTo(db, rows) };
  });
  return {
    full: rows.length === pageSize,
    scan: scanned(rows, after),
    messages: (
      await project(db, rows, parents, member.id, "out", options, link.id)
    ).map(({ row, parent, extra }) => {
      const agent = byId.get(row.senderId) as LineAgent;
      const { text, question, used, set } = content(row, !!extra.linkId);
      return {
        place: { at: row.createdAt, id: row.id },
        data: {
          chat: chatOf(link),
          ...extra,
          ...(options?.events && {
            thread: telegramThread(parent),
            ...(set && extra.files && { set }),
            ...(question && { question }),
            ...(used && { used }),
            ...(parent &&
              row.metadata.via === fromListener &&
              row.metadata.ref === `${parent.id}.waiting` && { waiting: true }),
            ...(row.metadata.via === fromListener &&
              row.metadata.format === "md" && { format: "md" }),
            ...(row.metadata.via === fromListener &&
              row.metadata.resume === "1" && { resume: true }),
          }),
          id: row.id,
          agent: brief(agent),
          several: listened.length > 1 || agent.id !== current?.id,
          text,
          at: row.createdAt,
          replyTo: parent
            ? { id: parent.id, ref: telegramRef(parent, link) }
            : null,
        },
      };
    }),
  };
}

type Extra = {
  chat?: "private";
  linkId?: string;
  files?: LineFileDescriptor[];
  expiresAt?: string;
  fileError?: "files_off" | "file_expired";
};

/** Read attachments with server access only after readFor selected the DMs. */
async function project(
  db: Db,
  rows: Message[],
  parents: Map<string, Message>,
  memberId: string,
  direction: "in" | "out",
  options?: LineProjection,
  chatLink?: string,
) {
  const messages: { row: Message; parent?: Message; extra: Extra }[] = [];
  if (!rows.length) return messages;
  const [member] = await db
    .select({ linkId: ours.telegramLink.id })
    .from(s.actor)
    .leftJoin(
      ours.telegramLink,
      and(
        eq(ours.telegramLink.actorId, s.actor.id),
        eq(ours.telegramLink.kind, "private"),
      ),
    )
    .where(and(eq(s.actor.id, memberId), eq(s.actor.kind, "human"), active));
  if (!member || (chatLink && chatLink !== member.linkId)) return messages;
  const { linkId } = member;
  const incoming = direction === "in";
  const agents = await ownAgents(db, memberId);
  const now = options?.now ?? new Date();
  for (const row of rows) {
    // Unconfirmed topics can be replayed after a listener downgrade.
    if (incoming && !options?.threads && telegramThread(row)) continue;
    const agentId = incoming ? row.recipientId : row.senderId;
    if (
      !agentId ||
      !agents.some((one) => one.id === agentId) ||
      row.channel !== dmChannel(memberId, agentId) ||
      !onLink(row, linkId)
    )
      continue;
    const via = row.metadata.via === (incoming ? fromTelegram : fromListener);
    const candidate = parents.get(row.replyToId ?? "");
    const parent =
      candidate?.channel === row.channel && onLink(candidate, linkId)
        ? candidate
        : undefined;
    // Older answers carried their link only on the Telegram parent.
    if (!incoming && via && candidate && !parent) continue;
    const extra: Extra = {};
    const scoped =
      via &&
      (row.metadata.link ||
        (!incoming && parent?.metadata.via === fromTelegram));
    if (scoped && linkId && options?.files) {
      if (options.linkId !== undefined && options.linkId !== linkId) continue;
      extra.linkId = linkId;
      // The member, their private link and their own agent all matched above.
      if (incoming && options.events) extra.chat = "private";
      if (row.metadata.files === "1") {
        if (!options.enabled) {
          extra.files = [];
          extra.fileError = "files_off";
        } else {
          try {
            Object.assign(
              extra,
              await lineFileMetadata(
                { db, now },
                { memberId, agentId, direction, linkId, messageId: row.id },
              ),
            );
          } catch (error) {
            if (error instanceof LineError && error.reason === "unknown")
              continue;
            if (
              !(
                error instanceof LineFileError &&
                error.reason === "file_expired"
              )
            )
              throw error;
            extra.files = [];
            extra.fileError = error.reason;
          }
        }
      }
    }
    messages.push({ row, parent, extra });
  }
  return messages;
}

function scanned(rows: Message[], after: Place) {
  const last = rows.at(-1);
  return last ? { at: last.createdAt, id: last.id } : after;
}

async function repliedTo(db: Db, rows: Message[]) {
  const ids = rows.flatMap(({ replyToId }) => (replyToId ? [replyToId] : []));
  const parents = ids.length
    ? await db
        .select(messageFields)
        .from(s.relayMessage)
        .where(inArray(s.relayMessage.id, ids))
    : [];
  return new Map((parents as Message[]).map((row) => [row.id, row]));
}
const telegramThread = (row?: Message) =>
  row?.metadata.via === fromTelegram ? (row.metadata.thread ?? null) : null;

/** Telegram's number of a message that came from this very chat. */
const telegramRef = ({ metadata }: Message, link: Link) =>
  metadata.via === fromTelegram && metadata.link === link.id
    ? metadata.files === "1"
      ? metadata.parts.split(",")[0]
      : metadata.ref
    : null;

/** Check an entire snapshot in two reads, even for eight busy threads. */
export async function aboutMessages(
  db: Db,
  { link, member }: Linked,
  ids: string[],
  agentId?: string,
) {
  const valid = ids.filter((id) => uuid.test(id));
  if (!valid.length) return new Map<string, never>();
  const rows: Message[] = await db
    .select(messageFields)
    .from(s.relayMessage)
    .where(inArray(s.relayMessage.id, valid));
  const agents = await ownAgents(db, member.id);
  const messages = rows.flatMap((row) => {
    const agent = agents.find((one) => one.id === row.recipientId);
    if (
      !agent ||
      (agentId && agent.id !== agentId) ||
      row.senderId !== member.id ||
      row.channel !== dmChannel(member.id, agent.id) ||
      row.metadata.via !== fromTelegram ||
      row.metadata.link !== link.id
    )
      return [];
    return [
      {
        chat: chatOf(link),
        id: row.id,
        ref: telegramRef(row, link) ?? null,
        agent: brief(agent),
        thread: telegramThread(row),
      },
    ];
  });
  return new Map(messages.map((message) => [message.id, message]));
}

/** What `taken` and `away` say about a message; nothing for one from elsewhere. */
export async function aboutMessage(
  db: Db,
  one: Linked,
  id: string,
  events = false,
  agentId?: string,
) {
  const rows = await aboutMessages(db, one, [id], agentId);
  const row = rows.get(id.toLowerCase());
  if (!row) return;
  const { thread, ...about } = row;
  return { ...about, ...(events && { thread }) };
}

const beyond = (at: typeof ours.lineAgent | typeof ours.telegramLink) =>
  sql`(${at.placeAt}, ${at.placeId}) < (m.created_at, m.id)`;

/** Telegram has this message and all before it. */
export async function delivered(
  ctx: LineContext,
  { link, member }: Linked,
  id: string,
) {
  const message = await messageById(ctx.db, id);
  const agents = (await ownAgents(ctx.db, member.id)).map(({ id }) => id);
  if (
    message?.recipientId !== member.id ||
    !agents.includes(message.senderId) ||
    !onLink(message, link.id)
  )
    throw new LineError("unknown", "There is no such message in this chat.");
  await whileLinked(ctx, link, async (ctx) => {
    await ctx.db.execute(
      sql`update ${ours.telegramLink} set place_at = m.created_at, place_id = m.id from relay_message m where ${ours.telegramLink.id} = ${link.id} and m.id = ${id} and ${beyond(ours.telegramLink)}`,
    );
    // Read in Telegram is read: the browser does not count it any more.
    const read = await direct(ctx.db, {
      to: member.id,
      from: agents,
      after: placeOf(link),
      upTo: { at: message.createdAt, id },
    });
    if (read.length)
      await markRelayRead(
        { ...ctx, actor: member, via: "api" },
        read.map(({ id }) => id),
      );
  });
}

// ------------------------------------------------------- the listener's side

/** An agent that listens, and the only person it talks to. */
export type Listener = { agent: Actor; person: Actor };

export async function listenerOf(db: Db, agent: Actor): Promise<Listener> {
  const [person] =
    agent.kind === "agent" && agent.ownerId
      ? await db
          .select()
          .from(s.actor)
          .where(
            and(
              eq(s.actor.id, agent.ownerId),
              eq(s.actor.kind, "human"),
              active,
            ),
          )
      : [];
  if (!person)
    throw new LineError(
      "not_agent",
      "Only an agent that belongs to a person can use the line.",
      "Run zack connect on this machine, then try again.",
    );
  return { agent, person };
}

/** Remembers the agent. Its first listener starts without old messages. */
export async function startListening(
  ctx: LineContext,
  { agent, person }: Listener,
) {
  lineOpen.returned.add(agent.id);
  await ctx.db
    .insert(ours.lineAgent)
    .values({ agentId: agent.id, firstAt: ctx.now.toISOString(), ...here })
    .onConflictDoNothing();
  const [row] = await ctx.db
    .select()
    .from(ours.lineAgent)
    .where(eq(ours.lineAgent.agentId, agent.id));
  const [link] = await ctx.db
    .select({ id: ours.telegramLink.id })
    .from(ours.telegramLink)
    .where(privateOf(person.id));
  return {
    place: placeOf(row),
    linked: !!link,
    language: await languageOfActor(ctx.db, person),
  };
}
/** The apps of an agent's person show whether it listens. */
export const listeningChanged = (
  bus: EventBus | undefined,
  { agent, person }: Listener,
) => tell(bus, "line.agent", person.id, agent.id);

/** What its own person wrote to an agent after `after`. */
export async function forAgent(
  db: Db,
  { agent, person }: Listener,
  after: Place,
  options?: LineProjection,
) {
  const { rows, parents } = await readFor(db, agent.id, async (db) => {
    const rows = await direct(db, { to: agent.id, from: [person.id], after });
    return { rows, parents: await repliedTo(db, rows) };
  });
  return {
    full: rows.length === pageSize,
    scan: scanned(rows, after),
    messages: (await project(db, rows, parents, person.id, "in", options)).map(
      ({ row, parent, extra }) => {
        return {
          place: { at: row.createdAt, id: row.id },
          data: {
            id: row.id,
            text: content(row).text,
            ...(options?.prompts &&
              lineOpen.bot?.prompts &&
              extra.files?.length && { fileText: true }),
            ...(options?.prompts &&
              extra.chat === "private" &&
              !row.replyToId &&
              content(row).ownCommand && { ownCommand: true }),
            ...(options?.prompts &&
              extra.chat === "private" &&
              row.metadata.thread && { excerpt: content(row).excerpt }),
            ...(options?.events &&
              row.metadata.via === fromTelegram && {
                model: row.metadata.model,
                effort: row.metadata.effort,
              }),
            ...(options?.events &&
              row.metadata.via === fromTelegram &&
              row.metadata.ref?.startsWith("pick.") && { pick: true }),
            at: row.createdAt,
            from: row.metadata.via === fromTelegram ? "telegram" : "zack",
            ...extra,
            ...(options?.live &&
              extra.chat === "private" &&
              !row.metadata.files && { live: true }),
            ...(options?.events &&
              telegramThread(row) && { thread: row.metadata.thread }),
            // The notice of a private answer says nothing about what it quotes.
            replyTo: parent
              ? {
                  id: parent.id,
                  text: content(parent, extra.chat === "private").text,
                }
              : null,
          },
        };
      },
    ),
  };
}

/** The listener has this message and all before it. */
export function taken(
  ctx: LineContext,
  { agent, person }: Listener,
  id: string,
) {
  const threads = lineOpen.agents.get(agent.id)?.threads;
  return inTurn(`taken:${agent.id}`, async () => {
    const message = await messageById(ctx.db, id);
    const [row] = await ctx.db
      .select()
      .from(ours.lineAgent)
      .where(eq(ours.lineAgent.agentId, agent.id));
    if (
      !row ||
      message?.recipientId !== agent.id ||
      message.senderId !== person.id
    )
      throw new LineError("unknown", "There is no such message for you.");
    const covered = await direct(ctx.db, {
      to: agent.id,
      from: [person.id],
      after: placeOf(row),
      upTo: { at: message.createdAt, id },
    });
    await ctx.db.execute(
      sql`update ${ours.lineAgent} set place_at = m.created_at, place_id = m.id from relay_message m where ${ours.lineAgent.agentId} = ${agent.id} and m.id = ${id} and ${beyond(ours.lineAgent)}`,
    );
    for (const one of covered) {
      // A confirmation from an older listener can pass a skipped topic.
      if (!threads && one.id !== id && telegramThread(one)) continue;
      tell(ctx.bus, "line.taken", person.id, one.id);
    }
  });
}

// ------------------------------------------------------------------ linking

/** Every private chat. One whose member was switched off or removed ends here. */
export async function linkedChats(ctx: LineContext): Promise<Linked[]> {
  const rows = await ctx.db
    .select({ link: ours.telegramLink, member: s.actor })
    .from(ours.telegramLink)
    .innerJoin(s.actor, eq(s.actor.id, ours.telegramLink.actorId))
    .where(privateChat);
  const live: Linked[] = [];
  for (const row of rows)
    if (row.member.disabledAt || row.member.removedAt)
      await unlink(ctx, row.member.id, row.link.id);
    else live.push(row);
  return live;
}

const linkedBy = async (ctx: LineContext, link: SQL | undefined) => {
  const [row] = await ctx.db
    .select({ link: ours.telegramLink, member: s.actor })
    .from(ours.telegramLink)
    .innerJoin(s.actor, eq(s.actor.id, ours.telegramLink.actorId))
    .where(link);
  if (!row) return undefined;
  if (!row.member.disabledAt && !row.member.removedAt) return row;
  // Whoever comes back connects again.
  await unlink(ctx, row.member.id, row.link.id);
  return undefined;
};
export const linkOfMember = (ctx: LineContext, memberId: string) =>
  linkedBy(ctx, privateOf(memberId));

/** The member behind a chat. Every call of the bot runs as this member. */
export async function linkOfChat(ctx: LineContext, chat: Chat) {
  const row = await linkedBy(
    ctx,
    and(
      eq(ours.telegramLink.kind, chat.kind),
      eq(ours.telegramLink.chatId, chat.id),
    ),
  );
  if (!row) throw notLinked();
  return row;
}
const notLinked = () =>
  new LineError(
    "not_linked",
    "This chat is not connected to Zack.",
    "Connect it in Zack under Settings.",
  );

/**
 * Writes for a chat in one transaction with its link, which cannot end
 * meanwhile; if it is gone, nothing is written. Events follow the commit.
 */
export async function whileLinked<T>(
  ctx: LineContext,
  link: Pick<Link, "id" | "actorId">,
  write: (ctx: LineContext, current: Link) => Promise<T>,
  missing = notLinked,
) {
  const events: LiveEvent[] = [];
  const bus = new EventBus();
  bus.subscribe((event) => events.push(event));
  const result = await ctx.db.transaction(async (db) => {
    const [row] = await db
      .select({ link: ours.telegramLink })
      .from(ours.telegramLink)
      .innerJoin(s.actor, eq(s.actor.id, ours.telegramLink.actorId))
      .where(
        and(
          eq(ours.telegramLink.id, link.id),
          eq(ours.telegramLink.actorId, link.actorId),
          eq(ours.telegramLink.kind, "private"),
          eq(s.actor.kind, "human"),
          active,
        ),
      )
      .for("update", { of: ours.telegramLink });
    if (!row) throw missing();
    return write({ ...ctx, db, bus }, row.link);
  });
  ctx.bus?.publish(events);
  return result;
}

async function deleteGroups(db: Db, owners: string[]) {
  await db
    .delete(ours.telegramLink)
    .where(
      and(
        eq(ours.telegramLink.kind, "group"),
        inArray(ours.telegramLink.actorId, owners),
      ),
    );

  // A relink must not bring the previous account's context back.
  const { lineWork: work, telegramLink: link } = ours;
  await db
    .update(work)
    .set({
      input: sql`jsonb_set(${work.input}, '{context}', coalesce((
      select jsonb_agg(item order by n)
      from jsonb_array_elements(${work.input}->'context') with ordinality as entries(item,n)
      where exists (select 1 from ${link} where ${link.id}::text = item->>'link' and ${link.kind} = 'private')
    ), '[]'::jsonb))`,
    })
    .where(sql`${work.input} ? 'context'`);
}

/** A stale disconnect must spare both the newer link and its groups. */
export async function unlink(
  ctx: LineContext,
  memberId: string,
  linkId?: string,
) {
  const gone = await writeTransaction(ctx.db, async (db) => {
    const rows = await db
      .delete(ours.telegramLink)
      .where(
        and(
          privateOf(memberId),
          linkId ? eq(ours.telegramLink.id, linkId) : undefined,
        ),
      )
      .returning({ id: ours.telegramLink.id });
    if (rows.length) await deleteGroups(db, [memberId]);
    return rows.length;
  });
  if (gone) tell(ctx.bus, "line.link", memberId);
}

/** A code for the member's own Start in Telegram. A new one ends the last. */
export async function makeLinkCode(
  db: Db,
  now: Date,
  memberId: string,
  timeZone?: string,
) {
  const code = randomBytes(24).toString("base64url");
  const values = {
    codeHash: hex(code),
    timeZone: timeZone ?? null,
    expiresAt: new Date(+now + codeMinutes * 60_000).toISOString(),
  };
  await db
    .insert(ours.telegramCode)
    .values({ actorId: memberId, ...values })
    .onConflictDoUpdate({ target: ours.telegramCode.actorId, set: values });
  return { code, expiresAt: values.expiresAt };
}

const oneLine = (max: number) =>
  z
    .string()
    .transform((text) => text.replace(/[\s\p{C}]+/gu, " ").trim())
    .transform((text) => text.slice(0, max));
export const linkInput = z.object({
  code: z.string().max(200),
  name: oneLine(100).transform((name) => name || "Telegram"),
  username: z
    .string()
    .regex(/^[A-Za-z0-9_]{1,64}$/)
    .nullish(),
});
/** Uses a code: from now on this chat is its member's, and only theirs. */
export async function linkChat(
  ctx: LineContext,
  chat: Chat,
  { code, name, username = null }: z.output<typeof linkInput>,
  credential: string,
): Promise<Linked> {
  const changed = await writeTransaction(ctx.db, async (db) => {
    // Again under the lock that a replacement holds too.
    if (!(await isLineCredential(db, credential))) throw noCredential();
    const [row] = await db
      .select({ code: ours.telegramCode, member: s.actor })
      .from(ours.telegramCode)
      .innerJoin(s.actor, eq(s.actor.id, ours.telegramCode.actorId))
      .where(and(eq(ours.telegramCode.codeHash, hex(code)), active));
    if (!row || Date.parse(row.code.expiresAt) <= +ctx.now)
      throw new LineError(
        "code",
        "This code is not valid any more.",
        "Press Connect Telegram in Zack again.",
      );
    const { member } = row;
    await db
      .delete(ours.telegramCode)
      .where(eq(ours.telegramCode.actorId, member.id));
    const old = await db
      .select()
      .from(ours.telegramLink)
      .where(
        and(
          privateChat,
          or(
            eq(ours.telegramLink.actorId, member.id),
            eq(ours.telegramLink.chatId, chat.id),
          ),
        ),
      );
    if (old.length) {
      await db.delete(ours.telegramLink).where(
        inArray(
          ours.telegramLink.id,
          old.map(({ id }) => id),
        ),
      );
      // A chat that changes hands also ends the former owner's groups.
      await deleteGroups(
        db,
        old.map(({ actorId }) => actorId),
      );
    }
    // What the member chose before stays; the account and the place are new.
    const own = old.find(({ actorId }) => actorId === member.id);
    const [link] = await db
      .insert(ours.telegramLink)
      .values({
        ...own,
        id: undefined,
        ...here,
        linkedAt: ctx.now.toISOString(),
        kind: chat.kind,
        chatId: chat.id,
        actorId: member.id,
        name,
        username,
        timeZone: row.code.timeZone ?? own?.timeZone ?? null,
      })
      .returning();
    const audit = new Audit(db, {
      actorId: member.id,
      via: "api",
      op: "line.link",
      proposed: false,
      at: ctx.now.toISOString(),
    });
    audit.restrictTo([member.id]);
    await audit.insert("inbox_item", {
      actorId: member.id,
      kind: "notice",
      action: "telegram",
      title: t(await languageOfActor(db, member), "line.notice", {
        account: username ? `${name} (@${username})` : name,
      }),
    });
    await audit.flush("Connected Telegram.");
    return { link, member, others: old, events: audit.events };
  });
  ctx.bus?.publish(changed.events);
  for (const id of new Set([
    changed.member.id,
    ...changed.others.map(({ actorId }) => actorId),
  ]))
    tell(ctx.bus, "line.link", id);
  return { link: changed.link, member: changed.member };
}

// ----------------------------------------------------------------- settings

const clock = z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/, "Write HH:MM.");
export const timeZoneInput = z
  .string()
  .max(64)
  .refine((zone) => {
    try {
      new Intl.DateTimeFormat("en", { timeZone: zone });
      return true;
    } catch {
      return false;
    }
  }, "Unknown time zone.");
export const settingsInput = z.strictObject({
  agent: z.string().max(80).nullable().optional(),
  from: clock.optional(),
  to: clock.optional(),
  morning: clock.nullable().optional(),
  timeZone: timeZoneInput.optional(),
});

export async function lineSettings(db: Db, { link, member }: Linked) {
  const agents = await ownAgents(db, member.id);
  return {
    agent: answering(agents, link.agentId)?.handle ?? null,
    from: link.wakeFrom,
    to: link.wakeTo,
    morning: link.morning,
    timeZone: link.timeZone ?? timezone({} as OpContext),
    language: await languageOfActor(db, member),
  };
}

export async function changeSettings(
  db: Db,
  { link, member }: Linked,
  input: z.output<typeof settingsInput>,
): Promise<Linked> {
  let agentId: string | null | undefined;
  if (typeof input.agent === "string") {
    const handle = input.agent.replace(/^@/, "").toLowerCase();
    const id = await agentIdFor(db, handle);
    const agent = (await ownAgents(db, member.id)).find((one) => one.id === id);
    if (!agent)
      throw new LineError("not_yours", "This is not an agent of yours.");
    if (!agent.firstAt)
      throw new LineError(
        "no_agent",
        "This agent has never listened.",
        "Run zack line on the machine where it lives.",
      );
    agentId = agent.id;
  } else agentId = input.agent;
  const set = {
    ...(agentId !== undefined && { agentId }),
    ...(input.from && { wakeFrom: input.from }),
    ...(input.to && { wakeTo: input.to }),
    ...(input.morning !== undefined && { morning: input.morning }),
    ...(input.timeZone && { timeZone: input.timeZone }),
  };
  if (!Object.keys(set).length) return { link, member };
  const [changed] = await db
    .update(ours.telegramLink)
    .set(set)
    .where(and(privateChat, eq(ours.telegramLink.id, link.id)))
    .returning();
  if (!changed) throw notLinked();
  return { link: changed, member };
}
