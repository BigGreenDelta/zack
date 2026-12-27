import { and, eq, gt, inArray, isNotNull, isNull, or, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { z } from "zod";
import { actorHandle } from "./agent-handles.ts";
import { type Db, writeTransaction } from "./db/index.ts";
import { actor } from "./db/schema.ts";
import {
  lineFile,
  telegramLink as link,
  lineWork as work,
} from "./db/schema-ours.ts";
import {
  type Chat,
  isLineCredential,
  type LineContext,
  LineError,
  type Listener,
  lineOpen,
  noCredential,
} from "./line.ts";
import { draftAnswer, draftFields } from "./line-draft.ts";
import { answerDraft, cancelDraft, sendDraft } from "./line-drafts.ts";
import { eventsEnabled } from "./line-events.ts";
import { lineUsed } from "./line-model.ts";
import { lineQuestion } from "./line-question.ts";
import { bindWorkFiles, workAttachments } from "./line-work-files.ts";
import { scrubSecrets } from "./relay.ts";

export const workEnabled = () =>
  eventsEnabled() && process.env.ZACK_LINE_WORK !== "off";
const unknown = () => new LineError("unknown", "Group or work not found.");
const busy = () => new LineError("slow_down", "Too many requests.");
const foreign = () =>
  new LineError("not_yours", "Choose your own group and agent.");
const chat = z.strictObject({
  kind: z.literal("private"),
  id: z.string().regex(/^[1-9]\d{0,19}$/),
});
const text = (max: number) =>
  z
    .string()
    .min(1)
    .refine(
      (value) =>
        !/[\ud800-\udfff]/u.test(value) && Array.from(value).length <= max,
    );
/** Telegram and the bot count UTF-16 units, not characters. */
const message = (max: number) =>
  text(max).refine((value) => value.length <= max);
const setup = z.strictObject({
  chat,
  group: z.string().regex(/^-[1-9]\d{0,18}$/),
  title: text(100),
  agent: z
    .string()
    .max(80)
    .regex(/^@?[a-z0-9][a-z0-9-]*$/i),
});
const disconnect = z.strictObject({ link: z.guid() });
const send = disconnect.extend({
  chat,
  ref: z.string().regex(/^\d{1,16}$/),
  thread: z
    .string()
    .regex(/^[1-9]\d{0,18}$/)
    .nullish(),
  text: message(4096),
  replyTo: z.guid().toLowerCase().optional(),
  add: z.guid().toLowerCase().optional(),
  own: z.literal(true).optional(),
  quiet: z.literal(true).optional(),
  resume: z.guid().toLowerCase().optional(),
  run: z.guid().toLowerCase().optional(),
  items: z
    .array(
      z.strictObject({
        id: z.guid().toLowerCase(),
        part: z.string().regex(/^[1-9]\d{0,15}$/),
        caption: z
          .string()
          .max(1024)
          .regex(/^[^\p{Cs}]*$/u),
        forwarded: z.literal(false),
      }),
    )
    .min(1)
    .max(10)
    .optional(),
  context: z
    .array(z.strictObject({ chat, text: message(8000) }))
    .max(50)
    .refine(
      (lines) =>
        lines.reduce((size, line) => size + line.text.length, 0) <= 8000,
    )
    .optional(),
});
const prompt = message(2000).refine((value) => !value.includes("\0"));
const payload = message(4000).refine((value) => !value.includes("\0"));
// A missing or malformed payload must never promote a webhook to a schedule.
const schedule = z.strictObject({ source: z.literal("schedule"), prompt });
const storedJob = z.union([
  schedule,
  z.strictObject({ source: z.literal("webhook"), prompt, text: payload }),
]);
const job = send.pick({ chat: true, link: true, thread: true }).extend({
  kind: z.literal("job"),
  agent: setup.shape.agent,
  key: z
    .string()
    .min(1)
    .max(128)
    .regex(/^[ -~]+$/),
  prompt,
  text: payload.optional(),
});
const draft = z.strictObject({
  ...draftFields,
  chat,
  agent: setup.shape.agent,
});
const isDraft = (body: unknown) =>
  (body as { kind?: unknown } | null)?.kind === "draft";
const done = z.strictObject({ run: z.guid() });
const stop = done.extend({ chat });
const fresh = send.pick({ chat: true, link: true, thread: true, own: true });

function parse<T extends z.ZodType>(shape: T, value: unknown) {
  const result = shape.safeParse(value);
  // A strict schema can name the rejected field. Keep it out of errors.
  if (!result.success) throw new LineError("input", "Invalid work request.");
  return result.data;
}

const active = and(isNull(actor.disabledAt), isNull(actor.removedAt));
async function privateLink(db: Db, { id }: Chat) {
  const [row] = await db
    .select({ id: link.id, member: link.actorId })
    .from(link)
    .innerJoin(actor, eq(actor.id, link.actorId))
    .where(
      and(
        eq(link.kind, "private"),
        eq(link.chatId, id),
        eq(actor.kind, "human"),
        active,
      ),
    );
  if (!row) throw new LineError("not_linked", "Private chat not connected.");
  return row;
}

const owner = alias(actor, "owner");
const home = alias(link, "home");
const group = eq(link.kind, "group");

/** Only the pinned agent of a still linked owner. Never pick a fallback. */
function groups(db: Db, id?: string) {
  return db
    .select({
      link: link.id,
      group: link.chatId,
      agentId: link.agentId,
      handle: actor.handle,
      name: actor.name,
      owner: sql<string>`${home.chatId}`.as("owner_chat"),
    })
    .from(link)
    .innerJoin(owner, eq(owner.id, link.actorId))
    .innerJoin(home, and(eq(home.actorId, owner.id), eq(home.kind, "private")))
    .innerJoin(
      actor,
      and(eq(actor.id, link.agentId), eq(actor.ownerId, owner.id)),
    )
    .where(
      and(
        group,
        id ? eq(link.id, id) : undefined,
        eq(owner.kind, "human"),
        isNull(owner.removedAt),
        isNull(owner.disabledAt),
        eq(actor.kind, "agent"),
        active,
      ),
    );
}

export async function workListener(db: Db, id: string) {
  const stream = lineOpen.agents.get(id);
  if (
    stream?.work &&
    (await stream.work.valid(db)) &&
    lineOpen.agents.get(id) === stream
  )
    return stream.work;
}

async function linkGroup(db: Db, input: z.output<typeof setup>) {
  const { member } = await privateLink(db, input.chat);
  const [agent] = await db
    .select({
      id: actor.id,
      owner: actor.ownerId,
      name: actor.name,
      handle: actor.handle,
    })
    .from(actor)
    .where(
      and(
        eq(actor.kind, "agent"),
        active,
        actorHandle(input.agent.replace(/^@/, "").toLowerCase()),
      ),
    );
  if (!agent) throw unknown();
  const [old] = await db
    .select({ actorId: link.actorId, id: link.id })
    .from(link)
    .where(and(group, eq(link.chatId, input.group)));
  if (agent.owner !== member || (old && old.actorId !== member))
    throw foreign();
  if (!(await workListener(db, agent.id)))
    throw new LineError("no_agent", "Connect a listener with group support.");
  if (old) await db.delete(link).where(eq(link.id, old.id));
  else if ((await db.$count(link, group)) >= 100) throw busy();
  const [row] = await db
    .insert(link)
    .values({
      kind: "group",
      chatId: input.group,
      name: scrubSecrets(input.title),
      actorId: member,
      agentId: agent.id,
      morning: null,
      linkedAt: sql`clock_timestamp()`,
      placeAt: sql`clock_timestamp()`,
      placeId: "ffffffff-ffff-ffff-ffff-ffffffffffff",
    })
    .returning({ link: link.id });
  return { ...row, agent: { handle: agent.handle, name: agent.name } };
}

const receiptEnd = sql`${work.createdAt} + interval '48 hours'`;
const expired = sql`${work.expiresAt} <= clock_timestamp()`;

export async function expireWork(db: Db) {
  // A job that timed out still owns its key for the second day.
  await db
    .delete(work)
    .where(
      and(
        expired,
        or(
          eq(work.kind, "group"),
          isNotNull(work.doneAt),
          sql`${receiptEnd} <= clock_timestamp()`,
        ),
      ),
    );
  await db
    .update(work)
    .set({
      input: null,
      answer: null,
      doneAt: work.expiresAt,
      expiresAt: receiptEnd,
    })
    .where(and(eq(work.kind, "job"), isNull(work.doneAt), expired));
}

function authors(db: Db, ids: string[], by: "chat" | "link") {
  return db
    .select({ link: link.id, chat: link.chatId, name: actor.name })
    .from(link)
    .innerJoin(actor, eq(actor.id, link.actorId))
    .where(
      and(
        eq(link.kind, "private"),
        eq(actor.kind, "human"),
        active,
        inArray(by === "chat" ? link.chatId : link.id, ids),
      ),
    );
}

function cleanText(value: string, limit: number) {
  return scrubSecrets(value)
    .slice(0, limit)
    .replace(/[\ud800-\udbff]$/, "");
}

// Keep only linked messages. A later account at that chat has another ID.
async function contextFor(db: Db, lines: z.output<typeof send>["context"]) {
  if (!lines?.length) return;
  const people = await authors(
    db,
    lines.map((line) => line.chat.id),
    "chat",
  );
  const ids = new Map(people.map((row) => [row.chat, row.link]));
  let left = 8000;
  const context = lines.flatMap(({ chat, text }) => {
    const link = ids.get(chat.id);
    if (!link || !left) return [];
    const clean = cleanText(text, left);
    left -= clean.length;
    return clean ? [{ link, text: clean }] : [];
  });
  if (context.length) return context;
}

export async function workTarget(db: Db, input: { chat: Chat; link: string }) {
  const from = await privateLink(db, input.chat);
  const [target] = await groups(db, input.link);
  if (!target?.agentId) throw unknown();
  return { link: target.link, agentId: target.agentId, sourceId: from.id };
}

/** The shared conversation of a topic, or one person's own beside it. */
type Conversation = {
  link: string;
  thread?: string | null;
  own?: string | false | null;
};
const inConversation = ({ link, thread, own }: Conversation) =>
  and(
    eq(work.linkId, link),
    thread ? eq(work.thread, thread) : isNull(work.thread),
    eq(work.own, !!own),
    own ? eq(work.fromLinkId, own) : undefined,
  );
export const conversationOf = (row: {
  link: string;
  thread: string | null;
  own: boolean;
  sourceId: string | null;
}): Conversation => ({
  link: row.link,
  thread: row.thread,
  own: row.own && row.sourceId,
});
export const sameConversation = (a: Conversation, b: Conversation) =>
  a.link === b.link &&
  (a.thread ?? null) === (b.thread ?? null) &&
  (a.own || null) === (b.own || null);

// Only one card is current per conversation. Once answered, a delivered card
// becomes an ordinary short-lived receipt again.
async function closeQuestion(db: Db, where: Conversation, source?: string) {
  const [closed] = await db
    .update(work)
    .set({
      questionOpen: false,
      expiresAt: sql`case when ${work.doneAt} is null then ${work.expiresAt} else clock_timestamp()+interval '48 hours' end`,
    })
    .where(
      and(
        inConversation(where),
        eq(work.questionOpen, true),
        source ? eq(work.fromLinkId, source) : undefined,
      ),
    )
    .returning({ run: work.id });
  return closed?.run ?? null;
}

// A private link may have no pin. A group always needs its pinned agent.
// Use this same route check for acceptance, both streams and the answer.
function jobRoutes(db: Db) {
  return db
    .select({
      link: link.id,
      kind: link.kind,
      target: link.chatId,
      chat: sql<string>`${home.chatId}`.as("owner_chat"),
      agentId: sql<string>`${actor.id}`.as("job_agent"),
    })
    .from(link)
    .innerJoin(owner, eq(owner.id, link.actorId))
    .innerJoin(home, and(eq(home.actorId, owner.id), eq(home.kind, "private")))
    .innerJoin(actor, eq(actor.ownerId, owner.id))
    .where(
      and(
        eq(owner.kind, "human"),
        isNull(owner.disabledAt),
        isNull(owner.removedAt),
        eq(actor.kind, "agent"),
        active,
        or(
          and(group, eq(link.agentId, actor.id)),
          and(
            eq(link.id, home.id),
            or(isNull(link.agentId), eq(link.agentId, actor.id)),
          ),
        ),
      ),
    )
    .as("route");
}

async function sendJob(db: Db, input: z.output<typeof job>) {
  if (!lineOpen.bot?.workJobs) throw unknown();
  await expireWork(db);
  const { member } = await privateLink(db, input.chat);
  const [agent] = await db
    .select({ id: actor.id, owner: actor.ownerId })
    .from(actor)
    .where(
      and(
        eq(actor.kind, "agent"),
        active,
        actorHandle(input.agent.replace(/^@/, "").toLowerCase()),
      ),
    );
  if (!agent) throw unknown();
  if (agent.owner !== member) throw foreign();
  const route = jobRoutes(db);
  const [target] = await db
    .select()
    .from(route)
    .where(
      and(
        eq(route.link, input.link),
        eq(route.chat, input.chat.id),
        eq(route.agentId, agent.id),
      ),
    );
  if (!target) throw foreign();
  const listener = await workListener(db, agent.id);
  const online = !!listener?.jobs;
  // This namespace cannot collide with group message or pick receipts.
  const key = `j.${input.key}`;
  const [old] = await db
    .select({ run: work.id, agentId: work.agentId, thread: work.thread })
    .from(work)
    .where(and(eq(work.linkId, target.link), eq(work.key, key)));
  if (old) {
    if (old.agentId !== agent.id || old.thread !== (input.thread ?? null))
      throw foreign();
    return { data: { run: old.run, online, duplicate: true } };
  }
  // One allowance across all of the owner's agents and destinations.
  // Include undelivered answers. Retries above never cost another slot.
  const waiting = await db.$count(
    work,
    and(
      eq(work.kind, "job"),
      isNull(work.doneAt),
      inArray(
        work.linkId,
        db.select({ id: link.id }).from(link).where(eq(link.actorId, member)),
      ),
    ),
  );
  if (waiting >= 20) throw busy();
  const [row] = await db
    .insert(work)
    .values({
      kind: "job",
      linkId: target.link,
      agentId: agent.id,
      key,
      thread: input.thread,
      input: {
        prompt: cleanText(input.prompt, 2000),
        ...(input.text === undefined
          ? { source: "schedule" as const }
          : { source: "webhook" as const, text: cleanText(input.text, 4000) }),
      },
    })
    .returning({ run: work.id });
  return {
    data: { ...row, online, duplicate: false },
    notify: () => {
      if (listener?.jobs) listener.notify(row.run);
    },
  };
}

async function sendWork(db: Db, input: z.output<typeof send>) {
  await expireWork(db);
  if (
    !!input.run !== !!input.items ||
    (input.replyTo && (input.run || !lineOpen.bot?.workQuestions)) ||
    (input.add && !lineOpen.bot?.workAdd) ||
    ((input.own || input.quiet || input.resume) && !lineOpen.bot?.workTalk) ||
    [input.replyTo, input.add, input.resume].filter(Boolean).length > 1 ||
    (input.quiet && (input.replyTo || input.resume)) ||
    (input.resume && input.run)
  )
    throw new LineError("input", "Invalid work request.");
  const target = await workTarget(db, input);
  const listener = await workListener(db, target.agentId);
  const online = input.replyTo ? !!listener?.questions : !!listener;
  const key = input.replyTo
    ? `pick.${input.ref}`
    : input.resume
      ? `go.${input.resume}`
      : `m.${input.ref}`;
  const [old] = await db
    .select({
      run: work.id,
      from: work.fromLinkId,
      replyTo: work.replyTo,
      thread: work.thread,
      addTo: work.addTo,
      done: work.doneAt,
    })
    .from(work)
    .where(and(eq(work.linkId, target.link), eq(work.key, key)));
  if (old) {
    if (
      input.replyTo &&
      (old.replyTo !== input.replyTo || old.thread !== (input.thread ?? null))
    )
      throw foreign();
    // A restarted bot can stage the same album under a new UUID.
    // Never bind those bytes to the original receipt.
    if (
      old.from !== target.sourceId ||
      (input.run && old.thread !== (input.thread ?? null))
    )
      throw unknown();
    const add = old.addTo
      ? old.done
        ? "joined"
        : "sent"
      : listener && !listener.adds
        ? "off"
        : "late";
    return { data: { run: old.run, online, ...(input.add && { add }) } };
  }
  // A listener that cannot tell these apart would answer in the shared
  // conversation, or answer talk that was not meant for it.
  if (
    (input.own && listener && !listener.talk) ||
    (input.quiet && !listener?.talk)
  )
    throw new LineError("no_agent", "Update the listener of this group.");
  let own = !!input.own;
  if (input.resume) {
    const cut = await currentWork(db, input.resume, target.agentId);
    if (!cut?.resume || cut.link !== target.link) throw unknown();
    if (
      cut.sourceId !== target.sourceId ||
      cut.thread !== (input.thread ?? null)
    )
      throw foreign();
    own = cut.own;
  }
  let add: "sent" | "late" | "off" | undefined;
  if (input.add) {
    const turn = await currentWork(db, input.add, target.agentId);
    add =
      listener && !listener.adds
        ? "off"
        : turn &&
            !turn.answer &&
            !turn.done &&
            sameConversation(conversationOf(turn), {
              link: target.link,
              thread: input.thread,
              own: own && target.sourceId,
            })
          ? "sent"
          : "late";
  }
  if (input.replyTo) {
    const question = await currentWork(db, input.replyTo, target.agentId);
    if (
      !question?.questionOpen ||
      question.sourceId !== target.sourceId ||
      question.link !== target.link ||
      question.thread !== (input.thread ?? null)
    )
      throw foreign();
    own = question.own;
    await closeQuestion(db, conversationOf(question));
  }
  if (input.run && (await db.$count(work, eq(work.id, input.run))))
    throw unknown();
  const waiting = await db.$count(
    work,
    and(
      eq(work.kind, "group"),
      eq(work.linkId, target.link),
      isNull(work.answer),
      isNull(work.doneAt),
    ),
  );
  const recent = await db.$count(
    work,
    and(
      eq(work.fromLinkId, target.sourceId),
      gt(work.createdAt, sql`clock_timestamp() - interval '1 minute'`),
    ),
  );
  if (waiting >= 20 || recent >= 10) throw busy();
  // A saved pick must not retain other members' background messages.
  const context = input.replyTo
    ? undefined
    : await contextFor(db, input.context);
  const files = input.items?.map((item) => item.id);
  const [row] = await db
    .insert(work)
    .values({
      kind: "group",
      id: input.run,
      replyTo: input.replyTo,
      addTo: add === "sent" ? input.add : undefined,
      own,
      linkId: target.link,
      agentId: target.agentId,
      fromLinkId: target.sourceId,
      ref: input.ref,
      key,
      thread: input.thread,
      input: {
        text: cleanText(input.text, 4096),
        ...(context && { context }),
        ...(files && { files }),
        ...(input.quiet && { quiet: true as const }),
      },
    })
    .returning({ run: work.id });
  if (files && input.items)
    await bindWorkFiles(
      db,
      row.run,
      target.agentId,
      target.link,
      target.sourceId,
      files,
      { ...input, items: input.items },
    );
  return {
    data: {
      ...row,
      online,
      ...(add && { add }),
    },
    notify: () => listener?.notify(row.run),
  };
}

// Telegram membership is checked by the bot. Never trust a supplied agent.
async function controlTarget(
  db: Db,
  input: z.output<typeof stop> | z.output<typeof fresh>,
) {
  const { id: source } = await privateLink(db, input.chat);
  if ("run" in input) {
    const row = await currentWork(db, input.run);
    if (
      row &&
      !row.done &&
      !row.answer &&
      (row.chat === input.chat.id || row.owner === input.chat.id)
    )
      return {
        agentId: row.agentId,
        source: row.sourceId,
        where: conversationOf(row),
      };
  } else {
    const [target] = await groups(db, input.link);
    if (target?.agentId)
      return {
        agentId: target.agentId,
        where: {
          link: target.link,
          thread: input.thread,
          own: input.own && source,
        },
      };
  }
}

/** Capture the open stream under the same lock as replay. Wake it after commit. */
export async function botWork(
  ctx: LineContext,
  credential: string,
  route: string,
  body: unknown,
) {
  const stopped: { question?: string | null } = {};
  const result = await writeTransaction(ctx.db, async (db) => {
    if (!(await isLineCredential(db, credential))) throw noCredential();
    if (route === "POST work/send" && isDraft(body)) {
      if (!workEnabled())
        throw new LineError("drafts_off", "Drafts are disabled.");
      return sendDraft(db, parse(draft, body));
    }
    if (!workEnabled()) throw unknown();
    switch (route) {
      case "POST work/stop":
      case "POST work/new": {
        const input =
          route === "POST work/stop" ? parse(stop, body) : parse(fresh, body);
        const own = "own" in input && !!input.own;
        if (own && !lineOpen.bot?.workTalk)
          throw new LineError("input", "Invalid work request.");
        const target = await controlTarget(db, input);
        const listener = target && (await workListener(db, target.agentId));
        // An older listener would reset the shared conversation.
        const feed = target && (!own || listener?.talk) && listener?.events;
        return {
          data: { sent: false },
          control:
            feed &&
            (() =>
              feed.control(async (tx, emit) => {
                if (
                  !(await isLineCredential(tx, credential)) ||
                  !workEnabled() ||
                  (await controlTarget(tx, input))?.agentId !== target.agentId
                )
                  return false;
                if (
                  "run" in input &&
                  target.source &&
                  feed.workStopCard &&
                  lineOpen.bot?.workStopCard
                )
                  stopped.question = await closeQuestion(
                    tx,
                    target.where,
                    target.source,
                  );
                else await closeQuestion(tx, target.where);
                // A new conversation knows nothing of a turn cut short before.
                if (!("run" in input))
                  await tx
                    .update(work)
                    .set({ resume: false })
                    .where(
                      and(inConversation(target.where), eq(work.resume, true)),
                    );
                return "run" in input
                  ? emit("workStop", {
                      run: input.run.toLowerCase(),
                      ...stopped,
                    })
                  : emit("workNew", {
                      link: input.link.toLowerCase(),
                      thread: input.thread ?? null,
                      ...(target.where.own && { own: target.where.own }),
                    });
              })),
        };
      }
      case "POST work/link":
        return {
          data: await linkGroup(db, parse(setup, body)),
          notify: groupsChanged,
        };
      case "POST work/unlink": {
        const input = parse(disconnect, body);
        const gone = await db
          .delete(link)
          .where(and(group, eq(link.id, input.link)))
          .returning({ id: link.id });
        return {
          data: { unlinked: true },
          notify: gone.length ? groupsChanged : undefined,
        };
      }
      case "POST work/send":
        if ((body as { kind?: unknown } | null)?.kind === "job")
          return sendJob(db, parse(job, body));
        return sendWork(db, parse(send, body));
      case "POST work/done": {
        const { run } = parse(done, body);
        if (cancelDraft(run)) return { data: { done: true } };
        // A source switched off before delivery can withdraw a queued job.
        const [pending] = await db
          .select({ agent: work.agentId })
          .from(work)
          .where(
            and(
              eq(work.id, run),
              eq(work.kind, "job"),
              isNull(work.doneAt),
              isNull(work.answer),
            ),
          );
        await db
          .update(work)
          .set({
            input: null,
            answer: null,
            used: null,
            addTo: null,
            doneAt: sql`clock_timestamp()`,
            expiresAt: sql`case when ${work.kind} = 'job' then ${receiptEnd} when ${work.questionOpen} then 'infinity'::timestamptz else clock_timestamp() + interval '48 hours' end`,
          })
          .where(and(eq(work.id, run), liveWork(true), isNull(work.doneAt)));
        await db.delete(lineFile).where(eq(lineFile.workId, run));
        const listener = pending && lineOpen.agents.get(pending.agent)?.work;
        return {
          data: { done: true },
          notify: () => {
            if (listener?.jobs)
              void listener.events?.control(async (_, emit) =>
                emit("workStop", { run: run.toLowerCase() }),
              );
          },
        };
      }
      default:
        throw unknown();
    }
  });
  if ("control" in result && result.control)
    return { sent: await result.control(), ...stopped };
  if ("notify" in result) result.notify?.();
  return result.data;
}

function groupsChanged() {
  lineOpen.bot?.groups?.();
  for (const { work } of lineOpen.agents.values()) work?.events?.links();
}

export async function workLinks(db: Db, agentId: string) {
  const rows = await groups(db).orderBy(link.id);
  return rows.filter((row) => row.agentId === agentId).map((row) => row.link);
}

export async function groupList(db: Db) {
  const rows = await groups(db).orderBy(link.id).limit(100);
  return {
    groups: rows.map(({ link, group, owner, handle, name }) => ({
      link,
      group,
      owner,
      agent: { handle, name },
    })),
  };
}

const liveWork = (jobs: boolean) =>
  and(
    jobs ? inArray(work.kind, ["group", "job"]) : eq(work.kind, "group"),
    gt(work.expiresAt, sql`clock_timestamp()`),
  );

export function waitingJobs(db: Db) {
  return db
    .select({ run: work.id, agentId: work.agentId })
    .from(work)
    .where(
      and(
        eq(work.kind, "job"),
        gt(work.expiresAt, sql`clock_timestamp()`),
        isNull(work.doneAt),
        isNull(work.answer),
      ),
    )
    .orderBy(work.createdAt, work.id);
}

/** Snapshot IDs only. Each delivery checks the links again. */
export function workQueue(db: Db, agentId: string | undefined, jobs: boolean) {
  return db
    .select({ run: work.id })
    .from(work)
    .where(
      and(
        liveWork(jobs && !!lineOpen.bot?.workJobs),
        isNull(work.doneAt),
        agentId
          ? and(eq(work.agentId, agentId), isNull(work.answer))
          : isNotNull(work.answer),
      ),
    )
    .orderBy(work.kind, work.createdAt, work.id);
}

export async function currentWork(db: Db, run: string, agentId?: string) {
  const target = groups(db).as("target");
  const [row] = await db
    .select({
      link: work.linkId,
      sourceId: work.fromLinkId,
      questionOpen: work.questionOpen,
      replyTo: work.replyTo,
      addTo: work.addTo,
      own: work.own,
      resume: work.resume,
      used: work.used,
      thread: work.thread,
      ref: work.ref,
      at: work.createdAt,
      input: work.input,
      answer: work.answer,
      done: work.doneAt,
      group: target.group,
      owner: target.owner,
      agentId: work.agentId,
      chat: link.chatId,
      from: actor.name,
    })
    .from(work)
    .innerJoin(
      target,
      and(eq(target.link, work.linkId), eq(target.agentId, work.agentId)),
    )
    .innerJoin(
      link,
      and(eq(link.id, work.fromLinkId), eq(link.kind, "private")),
    )
    .innerJoin(actor, eq(actor.id, link.actorId))
    .where(
      and(
        liveWork(false),
        eq(work.id, run),
        agentId ? eq(work.agentId, agentId) : undefined,
        eq(actor.kind, "human"),
        active,
      ),
    );
  return row;
}

async function currentJob(db: Db, run: string, agentId?: string) {
  const route = jobRoutes(db);
  const [row] = await db
    .select({
      link: work.linkId,
      key: work.key,
      thread: work.thread,
      input: work.input,
      answer: work.answer,
      done: work.doneAt,
      expiresAt: work.expiresAt,
      kind: route.kind,
      target: route.target,
      chat: route.chat,
    })
    .from(work)
    .innerJoin(
      route,
      and(eq(route.link, work.linkId), eq(route.agentId, work.agentId)),
    )
    .where(
      and(
        eq(work.kind, "job"),
        eq(work.id, run),
        gt(work.expiresAt, sql`clock_timestamp()`),
        agentId ? eq(work.agentId, agentId) : undefined,
      ),
    );
  return row;
}

// A queued schedule may have lost its pin or been withdrawn since the frame.
export async function privateSchedule(
  db: Db,
  listener: Listener,
  body: unknown,
) {
  const { run, link } = parse(done.extend({ link: z.guid() }), body);
  const id = listener.agent.id;
  if (!workEnabled() || !(await workListener(db, id))?.jobs) throw unknown();
  const row = await currentJob(db, run, id);
  if (
    !row ||
    row.link !== link ||
    row.kind !== "private" ||
    row.done ||
    row.answer
  )
    throw unknown();
  const result = schedule.safeParse(row.input);
  if (!result.success) throw unknown();
  return { prompt: result.data.prompt };
}

async function jobEvent(db: Db, run: string, agentId?: string) {
  const row = await currentJob(db, run, agentId);
  if (!row || row.done || !lineOpen.bot?.workJobs) return;
  const { link, thread, input, answer, expiresAt } = row;
  if (agentId) {
    const parsed = storedJob.safeParse(input);
    if (parsed.success && !answer) {
      const { source, ...content } = parsed.data;
      return {
        name: "work",
        data: {
          kind: "job",
          run,
          link,
          target: row.kind,
          ...content,
          expiresAt: new Date(expiresAt).toISOString(),
        },
      };
    }
  } else if (answer)
    return {
      name: "workAnswer",
      data: {
        kind: "job",
        run,
        key: row.key.slice(2),
        link,
        thread,
        ref: null,
        group: row.kind === "group" ? row.target : null,
        chat: { kind: "private", id: row.chat },
        parts: answer,
      },
    };
}

export type WorkCaps = {
  workFiles: boolean;
  workQuestions: boolean;
  workJobs: boolean;
  workAdd?: boolean;
  workTalk?: boolean;
  prompts?: boolean;
};
export async function workEvent(
  db: Db,
  run: string,
  agentId?: string,
  withContext = false,
  {
    workFiles: files,
    workQuestions: questions,
    workJobs: jobs,
    workAdd: adds = false,
    workTalk: talk = false,
    prompts = false,
  }: WorkCaps = {
    workFiles: false,
    workQuestions: false,
    workJobs: false,
  },
) {
  const row = await currentWork(db, run, agentId);
  if (!row && jobs) return jobEvent(db, run, agentId);
  if (!row || row.done) return;
  const { link, thread, from, input, answer, at, group, chat, ref } = row;
  if (agentId) {
    if (!answer && input) {
      if (
        (input.files && !files) ||
        (row.replyTo && !questions) ||
        ((row.own || input.quiet) && !talk)
      )
        return;
      const lines = withContext ? input.context : undefined;
      const people = lines?.length
        ? await authors(
            db,
            lines.map((line) => line.link),
            "link",
          )
        : [];
      const context = lines
        ? lines.flatMap(({ link, text }) => {
            const person = people.find((row) => row.link === link);
            return person ? [{ from: scrubSecrets(person.name), text }] : [];
          })
        : [];
      return {
        name: "work",
        data: {
          run,
          link,
          thread,
          from: scrubSecrets(from),
          text: input.text,
          ...(questions && lineOpen.bot?.workQuestions && { workQuestions: 1 }),
          ...(row.replyTo && { replyTo: row.replyTo }),
          ...(adds &&
            lineOpen.bot?.workAdd && {
              workAdd: 1,
              ...(row.addTo && { add: row.addTo }),
            }),
          ...(talk && lineOpen.bot?.workTalk && { workTalk: 1 }),
          ...(row.own && { own: row.sourceId }),
          ...(input.quiet && { quiet: true }),
          ...(files && lineOpen.bot?.workFiles && { workFiles: 1 }),
          ...(input.files &&
            prompts &&
            lineOpen.bot?.prompts && { fileText: true }),
          ...(input.files &&
            (await workAttachments(db, run, "in", input.files))),
          ...(context.length && { context }),
          at: new Date(at).toISOString(),
        },
      };
    }
  } else if (answer) {
    // An answer without words needs a bot that knows it is one.
    if (!answer.length && !talk) return;
    const joined = adds
      ? await db
          .select({ run: work.id, ref: work.ref })
          .from(work)
          .where(and(eq(work.addTo, run), isNotNull(work.doneAt)))
          .orderBy(work.createdAt, work.id)
      : [];
    return {
      name: "workAnswer",
      data: {
        run,
        link,
        group,
        thread,
        chat: { kind: "private", id: chat },
        ref,
        ...(joined.length && { joined }),
        ...(talk && {
          ...(!answer.length && { silent: true }),
          ...(row.resume && { resume: true }),
          ...(row.used && { used: row.used }),
        }),
        parts: await Promise.all(
          answer.map(async ({ files: ids, question, ...part }) => ({
            ...part,
            ...(questions && question && row.questionOpen && { question }),
            ...(ids && files && (await workAttachments(db, run, "out", ids))),
          })),
        ),
      },
    };
  }
}

const answer = done.extend({
  joined: z.array(z.guid().toLowerCase()).max(32).optional(),
  silent: z.literal(true).optional(),
  resume: z.literal(true).optional(),
  used: lineUsed.optional(),
  parts: z
    .array(
      z.strictObject({
        text: message(4000),
        format: z.literal("md").optional(),
        question: lineQuestion.optional(),
        files: z.array(z.guid().toLowerCase()).min(1).max(10).optional(),
      }),
    )
    .max(12)
    .refine((parts) =>
      parts.every(
        (part, index) =>
          !part.question || (index === parts.length - 1 && !part.files),
      ),
    ),
});

export async function answerWork(
  ctx: LineContext,
  listener: Listener,
  verify: (db: Db) => Promise<void>,
  body: unknown,
) {
  if (isDraft(body)) {
    const reply = parse(draftAnswer, body);
    return writeTransaction(ctx.db, async (db) => {
      await verify(db);
      if (!workEnabled()) throw unknown();
      return answerDraft(db, listener, reply);
    });
  }
  const { run, parts, joined, silent, resume, used } = parse(answer, body);
  if (!parts.length !== !!silent)
    throw new LineError("input", "Invalid work request.");
  const notify = await writeTransaction(ctx.db, async (db) => {
    await verify(db);
    if (!workEnabled()) throw unknown();
    const row = await currentWork(db, run, listener.agent.id);
    if (!row) {
      if (!(await workListener(db, listener.agent.id))?.jobs) throw unknown();
      const job = await currentJob(db, run, listener.agent.id);
      if (!job) throw unknown();
      if (job.answer || job.done) return;
      if (silent || parts.some((part) => part.files || part.question))
        throw new LineError("input", "Jobs accept text only.");
    } else if (row.answer || row.done) return;
    // Somebody who asked always gets a word back.
    if (silent && !row?.input?.quiet)
      throw new LineError("input", "Only talk can go without an answer.");
    const questionOpen = !!parts.at(-1)?.question;
    if (row && questionOpen) {
      if (
        !(await workListener(db, row.agentId))?.questions ||
        !lineOpen.bot?.workQuestions
      )
        throw new LineError("input", "Questions are unavailable.");
      await closeQuestion(db, conversationOf(row));
    }
    const ids = parts.flatMap((part) => part.files ?? []);
    if (ids.length) {
      if (!row?.sourceId) throw unknown();
      await bindWorkFiles(db, run, row.agentId, row.link, row.sourceId, ids);
    }
    if (row && joined?.length) {
      const taken = await db
        .update(work)
        .set({
          input: null,
          doneAt: sql`clock_timestamp()`,
          expiresAt: sql`clock_timestamp() + interval '48 hours'`,
        })
        .where(
          and(
            inArray(work.id, joined),
            eq(work.addTo, run),
            eq(work.agentId, row.agentId),
            isNull(work.answer),
            isNull(work.doneAt),
          ),
        )
        .returning({ id: work.id });
      if (taken.length)
        await db.delete(lineFile).where(
          inArray(
            lineFile.workId,
            taken.map(({ id }) => id),
          ),
        );
    }
    await db
      .update(work)
      .set({
        questionOpen,
        addTo: null,
        ...(row && { resume: !!resume, used }),
        answer: parts.map(({ question, ...part }) => ({
          ...part,
          ...(question && {
            question: parse(
              lineQuestion,
              JSON.parse(
                JSON.stringify(question, (_, value) =>
                  typeof value === "string" ? scrubSecrets(value) : value,
                ),
              ),
            ),
          }),
          // A short secret grows when it is replaced.
          text: cleanText(part.text, 4000),
        })),
      })
      .where(eq(work.id, run));
    return lineOpen.bot?.answer;
  });
  notify?.(run);
  return { accepted: true };
}
