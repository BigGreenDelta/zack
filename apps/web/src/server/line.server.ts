import {
  type Actor,
  type Db,
  type LiveEvent,
  normalizeOpError,
  OpError,
  requireAccess,
  writeTransaction,
} from "@zack/core";
import { z } from "zod";
import {
  aboutMessage,
  agentChoices,
  answerInput,
  type Chat,
  changeSettings,
  chatOf,
  delivered,
  forAgent,
  forMember,
  isLineCredential,
  type LineContext,
  LineError,
  type LineReason,
  type Linked,
  lineOpen,
  lineReasons,
  lineSeen,
  lineSettings,
  lineTiming,
  linkChat,
  linkedChats,
  linkInput,
  linkOfChat,
  linkOfMember,
  listenerOf,
  listeningChanged,
  noCredential,
  type Place,
  placeOf,
  sendInput,
  sendToAgent,
  sendToPerson,
  settingsInput,
  startListening,
  taken,
  unlink,
} from "../../../../packages/core/src/line";
import {
  lineCards,
  lineToday,
  pressCard,
  pressInput,
} from "../../../../packages/core/src/line-cards";
import {
  checkDrafts,
  closeDrafts,
} from "../../../../packages/core/src/line-drafts";
import {
  type AgentFeed,
  agentEvent,
  agentEventInput,
  botEvent,
  botEventInput,
  eventsEnabled,
  type Forward,
  forBot,
  instanceId,
} from "../../../../packages/core/src/line-events";
import { LineFileError } from "../../../../packages/core/src/line-files";
import {
  answerWork,
  botWork,
  expireWork,
  groupList,
  privateSchedule,
  type WorkCaps,
  waitingJobs,
  workEnabled,
  workEvent,
  workLinks,
  workListener,
  workQueue,
} from "../../../../packages/core/src/line-work";
import {
  showWork,
  type WorkFeed,
  type WorkForward,
  workProgress,
} from "../../../../packages/core/src/line-work-events";
import {
  addedEvent,
  joinWork,
} from "../../../../packages/core/src/line-work-join";
import { relayBodyLimit } from "../../../../packages/core/src/relay";
import { boundedBody } from "./http.server";
import {
  agentFile,
  botFile,
  fileFailure,
  filesEnabled,
} from "./line-files.server";
import { identify, type RelayRuntime } from "./relay.server";
import { getRuntime } from "./runtime.server";

/**
 * `/api/v1/line/`: the door of the Telegram line. The bot comes with the line
 * credential, which opens nothing else in Zack; a listener comes with its
 * agent's own sign-in and gets `agent/` only. What each may do is decided in
 * `packages/core/src/line.ts`. Nothing here writes a text, a code or a
 * credential to the log.
 */

export const lineHeartbeat = { ms: 20_000 };
const maxBody = 64 * 1024;
const noStore = { "cache-control": "no-store" };

const ok = (data: unknown) =>
  Response.json({ ok: true, data }, { headers: noStore });

const reasonOf: Record<string, LineReason> = {
  unauthorized: "sign_in",
  forbidden: "read_only",
  not_found: "unknown",
  conflict: "settled",
  validation: "input",
};
function failure(error: unknown, request: Request) {
  const known =
    error instanceof LineFileError
      ? fileFailure(error)
      : normalizeOpError(error);
  const reason =
    known instanceof LineError
      ? known.reason
      : (reasonOf[known.code] ?? "internal");
  if (reason === "internal" && !request.signal.aborted)
    console.error(
      "Zack line request failed.",
      error instanceof Error ? error.name : "",
    );
  const { code, message, hint } = known;
  return Response.json(
    { ok: false, error: { code, reason, message, hint } },
    { status: lineReasons[reason][1], headers: noStore },
  );
}

async function body<T extends z.ZodType>(
  request: Request,
  shape: T,
  limit = maxBody,
  event = false,
) {
  if (
    !/^application\/json(?:\s*;|$)/i.test(
      request.headers.get("content-type") ?? "",
    )
  )
    // i18n-ignore: stable agent or HTTP protocol text
    throw new OpError("validation", "Send an application/json body.");
  const text = (await boundedBody(request, limit)).toString("utf8");
  let value: unknown;
  try {
    // PostgreSQL stores no NUL character; without this it would be a 5xx.
    value = JSON.parse(text, (_, part) =>
      typeof part === "string" ? part.replaceAll("\0", "") : part,
    );
  } catch {
    // i18n-ignore: stable agent or HTTP protocol text
    throw new OpError("validation", "Invalid JSON.");
  }
  if (
    event &&
    Buffer.byteLength(text) > 16 * 1024 &&
    (value as { kind?: unknown } | null)?.kind !== "reply" &&
    !(value as { approvals?: unknown } | null)?.approvals
  )
    throw new LineError("input", "Event too large.");
  return shape.parse(value);
}

const bearer = (request: Request) =>
  /^Bearer (\S+)$/i.exec(request.headers.get("authorization") ?? "")?.[1] ?? "";

const withChat = z.object({
  chat: z.object({
    // Groups use the work routes.
    kind: z.literal("private"),
    id: z.string().regex(/^[1-9]\d{0,19}$/),
  }),
});
const chatAnd = <S extends z.ZodRawShape>(shape: z.ZodObject<S>) =>
  shape.extend(withChat.shape);
const byId = z.object({ id: z.string().max(64) });
const fileResult = (result: unknown) =>
  result instanceof Response ? result : ok(result);
const wantsEvents = (request: Request) =>
  eventsEnabled() && new URL(request.url).searchParams.get("events") === "1";
const wantsWork = (request: Request) =>
  workEnabled() && new URL(request.url).searchParams.get("work") === "1";
const wantsFiles = (request: Request) =>
  new URL(request.url).searchParams.get("files") === "1";
const botSettings = async (ctx: LineContext, one: Linked) => ({
  ...(await lineSettings(ctx.db, one)),
  linkId: one.link.id,
  linkedAt: new Date(one.link.linkedAt).toISOString(),
});

export function createLineHandler(runtime: () => Promise<RelayRuntime>) {
  return async function line(request: Request, path: string) {
    try {
      const { db, bus, push, background } = await runtime();
      const ctx: LineContext = { db, bus, push, background, now: new Date() };
      const route = `${request.method} ${path.replace(/^\/+|\/+$/g, "")}`;
      return / agent(\/|$)/.test(route)
        ? await listenerRoute(ctx, request, route)
        : await botRoute(ctx, request, route);
    } catch (error) {
      return failure(error, request);
    }
  };
}
export const line = createLineHandler(getRuntime);

// i18n-ignore-start: stable agent or HTTP protocol text
const noRoute = () =>
  new LineError("unknown", "Unknown address under /api/v1/line/.");
// i18n-ignore-end

async function botRoute(ctx: LineContext, request: Request, route: string) {
  const credential = bearer(request);
  if (!(await isLineCredential(ctx.db, credential))) throw noCredential();
  if (route.startsWith("POST work/"))
    return ok(
      await botWork(
        ctx,
        credential,
        route,
        await body(
          request,
          z.unknown(),
          route === "POST work/send" ? 96 * 1024 : maxBody,
        ),
      ),
    );
  if (route.startsWith("POST files/"))
    return fileResult(await botFile(ctx, request, route, credential));
  const { db } = ctx;
  const linked = (chat: Chat) => linkOfChat(ctx, chat);
  /** Asks again: a body may arrive long after the credential was replaced. */
  const read = async <T extends z.ZodType>(from: Request, shape: T) => {
    const input = await body(from, shape);
    if (!(await isLineCredential(db, credential))) throw noCredential();
    return input;
  };
  switch (route) {
    case "GET stream":
      return botStream(ctx, request, credential);
    case "POST event": {
      const forward = lineOpen.bot?.forward;
      return ok(
        await botEvent(ctx, await read(request, botEventInput), forward),
      );
    }
    case "POST bot": {
      const { username } = await read(
        request,
        z.object({
          username: z
            .string()
            .transform((name) => name.replace(/^@/, ""))
            .pipe(z.string().regex(/^[A-Za-z0-9_]{3,64}$/)),
        }),
      );
      await lineSeen(ctx, credential, username);
      return ok({
        username,
        ...(filesEnabled() && { files: 1 }),
        ...(eventsEnabled() && { events: 1 }),
        ...(workEnabled() && { work: 1, workJobs: 1, workDrafts: 1 }),
        textLimit: relayBodyLimit,
        heartbeatMs: lineHeartbeat.ms,
        awayMs: lineTiming.awayMs,
      });
    }
    case "POST link": {
      const { chat, ...input } = await read(request, chatAnd(linkInput));
      const one = await linkChat(ctx, chat, input, credential);
      const settings = await botSettings(ctx, one);
      const { handle, name } = one.member;
      return ok({
        member: { handle, name, language: settings.language },
        settings,
      });
    }
    case "POST unlink": {
      const { chat } = await read(request, withChat);
      const one = await linked(chat).catch((error) => {
        if (error instanceof LineError) return undefined;
        throw error;
      });
      if (one) await unlink(ctx, one.member.id, one.link.id);
      return ok({ unlinked: true });
    }
    case "POST send": {
      const { chat, ...input } = await read(request, chatAnd(sendInput));
      return ok(await sendToAgent(ctx, await linked(chat), input));
    }
    case "POST delivered": {
      const { chat, id } = await read(request, chatAnd(byId));
      await delivered(ctx, await linked(chat), id);
      return ok({ delivered: true });
    }
    case "POST agents": {
      const { chat } = await read(request, withChat);
      const { link, member } = await linked(chat);
      const choices = await agentChoices(db, member.id, link.agentId);
      const agents = await Promise.all(
        choices.map(async ({ id, info }) =>
          workEnabled() && (await workListener(db, id))
            ? { ...info, groups: true }
            : info,
        ),
      );
      return ok({ agents });
    }
    case "POST settings": {
      const { chat, set } = await read(
        request,
        chatAnd(z.object({ set: settingsInput.optional() })),
      );
      let one = await linked(chat);
      if (set) {
        one = await writeTransaction(db, (tx) => changeSettings(tx, one, set));
        changedLink(ctx, one);
      }
      return ok(await botSettings(ctx, one));
    }
    case "POST today": {
      const { chat } = await read(request, withChat);
      return ok(await lineToday(ctx, await linked(chat)));
    }
    case "POST cards": {
      const { chat } = await read(request, withChat);
      return ok(await lineCards(ctx, await linked(chat)));
    }
    case "POST press": {
      const { chat, ...press } = await read(request, chatAnd(pressInput));
      return ok({
        result: await pressCard(ctx, await linked(chat), press, credential),
      });
    }
    default:
      throw noRoute();
  }
}
/** The member's own apps show the new settings. */
const changedLink = (ctx: LineContext, { member }: Linked) =>
  ctx.bus?.publish([
    {
      entity: "line",
      id: member.id,
      op: "line.link",
      actorId: member.id,
      audience: [member.id],
    },
  ]);

async function listenerRoute(
  ctx: LineContext,
  request: Request,
  route: string,
) {
  // No browser session here: a listener brings its agent's own sign-in.
  const fileRoute = route.startsWith("POST agent/files/");
  if (
    !request.headers.has("authorization") ||
    ((fileRoute || (route === "GET agent/stream" && wantsFiles(request))) &&
      !bearer(request))
  )
    // i18n-ignore: stable agent or HTTP protocol text
    throw new LineError("sign_in", "Supply the sign-in of your agent.");
  const who = await identify(request, ctx.db);
  const listener = await listenerOf(ctx.db, who.actor as Actor);
  requireAccess(who, "zack line", "write");
  // The agent may have changed hands while an upload or a stream waited.
  const current = async (transaction?: Db) => {
    const db = transaction ?? ctx.db;
    // A second connection here could wait forever for a full pool.
    const fresh = await identify(request, db, false, transaction);
    requireAccess(fresh, "zack line", "write");
    const { agent, person } = await listenerOf(db, fresh.actor as Actor);
    return agent.id === listener.agent.id && person.id === listener.person.id;
  };
  const verify = async (transaction?: Db) => {
    if (!(await current(transaction)))
      // i18n-ignore: stable agent or HTTP protocol text
      throw new LineError("unknown", "Message not found.");
  };
  if (fileRoute)
    return fileResult(await agentFile(ctx, request, route, listener, verify));
  switch (route) {
    case "GET agent/stream":
      return agentStream(ctx, request, listener, current);
    case "POST agent/work/event": {
      const feed = lineOpen.agents.get(listener.agent.id)?.work?.events;
      return ok(
        await workProgress(
          ctx,
          listener,
          verify,
          feed,
          await body(request, z.unknown(), 16 * 1024),
        ),
      );
    }
    case "POST agent/work/schedule": {
      const input = await body(request, z.unknown(), 1024);
      await verify();
      return ok(await privateSchedule(ctx.db, listener, input));
    }
    case "POST agent/work/join":
      return ok(
        await joinWork(
          ctx,
          listener,
          verify,
          await body(request, z.unknown(), 1024),
        ),
      );
    case "POST agent/work/answer":
      return ok(
        await answerWork(
          ctx,
          listener,
          verify,
          await body(request, z.unknown(), 256 * 1024),
        ),
      );
    case "POST agent/event": {
      const feed = lineOpen.agents.get(listener.agent.id)?.feed;
      const input = await body(request, agentEventInput, maxBody, true);
      await verify();
      return ok(await agentEvent(ctx, listener, input, feed));
    }
    case "POST agent/taken": {
      const { id } = await body(request, byId);
      await verify();
      await taken(ctx, listener, id);
      return ok({ taken: true });
    }
    case "POST agent/answer": {
      const input = await body(request, answerInput);
      await verify();
      return ok(await sendToPerson(ctx, listener, input));
    }
    default:
      throw noRoute();
  }
}

// ------------------------------------------------------------------ streams

type Stream = {
  event: (name: string, data: unknown, id?: string) => void;
  /** Runs one step after the other; a failed one ends the stream. */
  next: (step: () => Promise<void>) => Promise<void>;
  close: () => void;
  readonly closed: boolean;
  readonly behind: boolean;
};

/**
 * Server-sent events with a heartbeat. `start` returns what to undo at the
 * end. The sign-in is asked again on every heartbeat.
 */
function sse(
  request: Request,
  stillValid: () => Promise<boolean>,
  start: (stream: Stream) => () => void,
) {
  const encoder = new TextEncoder();
  let end = () => {};
  const events = new ReadableStream<Uint8Array>({
    start(controller) {
      let closed = false;
      let undo = () => {};
      let line: Promise<void> = Promise.resolve();
      let pending = 0;
      const send = (text: string) => {
        if (closed) return;
        // A reader that stopped reading is dropped, not buffered forever.
        if (controller.desiredSize !== null && controller.desiredSize < -1000)
          return stream.close();
        controller.enqueue(encoder.encode(text));
      };
      const stream: Stream = {
        event: (name, data, id) =>
          send(
            `event: ${name}\n${id ? `id: ${id}\n` : ""}data: ${JSON.stringify(data)}\n\n`,
          ),
        next(step) {
          pending++;
          line = line
            .then(() => (closed ? undefined : step()))
            .catch(() => stream.close())
            .finally(() => {
              pending--;
            });
          return line;
        },
        get behind() {
          return pending > 1 || (controller.desiredSize ?? 0) <= 0;
        },
        close() {
          if (closed) return;
          end();
          try {
            controller.close();
          } catch {}
        },
        get closed() {
          return closed;
        },
      };
      const timer = setInterval(async () => {
        if (await stillValid().catch(() => false)) send(": heartbeat\n\n");
        else stream.close();
      }, lineHeartbeat.ms);
      timer.unref?.();
      end = () => {
        if (closed) return;
        closed = true;
        clearInterval(timer);
        request.signal.removeEventListener("abort", stream.close);
        undo();
      };
      if (request.signal.aborted) return stream.close();
      request.signal.addEventListener("abort", stream.close, { once: true });
      send("retry: 3000\n\n");
      undo = start(stream);
      if (closed) undo();
    },
    cancel: () => end(),
  });
  return new Response(events, {
    headers: {
      "content-type": "text/event-stream; charset=utf-8",
      "cache-control": "no-cache, no-transform",
      "x-accel-buffering": "no",
    },
  });
}

/** Subscribe under the snapshot lock so a new row gets exactly one turn. */
async function startWork(
  ctx: LineContext,
  stream: Stream,
  valid: (db: Db) => Promise<boolean>,
  attach: (notify: (run: string) => void) => void,
  agentId: string | undefined,
  caps: WorkCaps,
  links?: (db: Db) => Promise<void>,
  beforeReplay?: () => Promise<void>,
) {
  const send = (run: string) =>
    writeTransaction(ctx.db, async (db) => {
      if (!(await valid(db))) return stream.close();
      const event = await workEvent(db, run, agentId, !!links, caps);
      if (event) stream.event(event.name, event.data);
    });
  const pending = await writeTransaction(ctx.db, async (db) => {
    if (!(await valid(db))) {
      stream.close();
      return [];
    }
    if (!agentId) stream.event("groups", await groupList(db));
    await links?.(db);
    const rows = await workQueue(db, agentId, caps.workJobs);
    // A capable listener may have connected while the bot was away.
    if (!agentId && caps.workJobs) {
      for (const row of await waitingJobs(db)) {
        const feed = lineOpen.agents.get(row.agentId)?.work;
        if (feed?.jobs) feed.notify(row.run);
      }
    }
    attach((run) => void stream.next(() => send(run)));
    return rows;
  });
  // Offer unread private messages before a job can take a private slot.
  await beforeReplay?.();
  for (const { run } of pending) {
    if (stream.closed) return;
    await send(run);
  }
}

function botStream(ctx: LineContext, request: Request, credential: string) {
  const stillValid = (db = ctx.db) => isLineCredential(db, credential);
  const files = wantsFiles(request);
  const enabled = filesEnabled();
  const work = wantsEvents(request) && wantsWork(request);
  const query = new URL(request.url).searchParams;
  const workQuestions = work && query.get("workQuestions") === "1";
  const workStopCard = workQuestions && query.get("workStopCard") === "1";
  const workDrafts = work && query.get("workDrafts") === "1";
  const workJobs = work && query.get("workJobs") === "1";
  const workAdd = work && query.get("workAdd") === "1";
  const workTalk = work && query.get("workTalk") === "1";
  const workFiles = work && enabled && query.get("workFiles") === "1";
  return sse(request, stillValid, (stream) => {
    /** What this bot knows: each member's chat, and how far it was sent. */
    const known = new Map<string, { chat: Chat; link: string; place: Place }>();
    const now = (): LineContext => ({ ...ctx, now: new Date() });
    const learn = ({ link, member }: Linked) =>
      known.set(member.id, {
        chat: chatOf(link),
        link: link.id,
        place: placeOf(link),
      });

    const send = async (memberId: string) => {
      for (;;) {
        const at = known.get(memberId);
        const one = at && (await linkOfMember(now(), memberId));
        if (!at || one?.link.id !== at.link) return;
        const { messages, full, scan } = await forMember(
          ctx.db,
          one,
          at.place,
          {
            events: mine.events,
            files,
            enabled,
            linkId: at.link,
            now: new Date(),
          },
        );
        if (messages.length) {
          if (!(await stillValid())) return stream.close();
          if ((await linkOfMember(now(), memberId))?.link.id !== at.link)
            return;
          for (const { data } of messages)
            stream.event("message", data, data.id);
        }
        at.place = scan;
        if (!full || stream.closed) return;
      }
    };
    /** Connected, disconnected, another account, or switched off. */
    const look = async (memberId: string) => {
      const at = known.get(memberId);
      const one = await linkOfMember(now(), memberId);
      if (at && at.chat.id !== one?.link.chatId) {
        known.delete(memberId);
        // Another member may have connected this very account meanwhile.
        const elsewhere = (await linkedChats(now())).some(
          ({ link }) => link.chatId === at.chat.id,
        );
        if (!elsewhere) stream.event("unlinked", { chat: at.chat });
      }
      if (one && one.link.id !== known.get(memberId)?.link) {
        learn(one);
        await send(memberId);
      }
    };
    const say = async (name: string, memberId: string, id: string) => {
      const one = known.has(memberId) && (await linkOfMember(now(), memberId));
      const about = one && (await aboutMessage(ctx.db, one, id, mine.events));
      if (about) stream.event(name, about);
    };

    const heard = (event: LiveEvent) => {
      const { entity, op, id, actorId, audience } = event;
      if (op === "line.link" || entity === "actor" || event.accessChanged) {
        checkDrafts(
          ctx.db,
          op === "line.link" ? (actorId ?? undefined) : undefined,
        );
        mine.groups?.();
      }
      if (op === "relay.message") {
        for (const member of audience ?? [])
          if (member !== actorId && known.has(member))
            stream.next(() => send(member));
      } else if (op === "line.taken" || op === "line.away") {
        if (actorId) stream.next(() => say(op.slice(5), actorId, id));
      } else if (op === "line.credential")
        stream.next(async () => {
          if (!(await stillValid())) stream.close();
        });
      else if (op === "line.link") {
        for (const member of audience ?? []) stream.next(() => look(member));
      } else if (entity === "actor" && known.has(id))
        stream.next(() => look(id));
    };
    const unsubscribe = ctx.bus?.subscribe(heard);
    const forward: Forward = async (feed, steps, reply) => {
      if (steps && stream.behind) return false;
      const state = feed.state;
      let sent = false;
      await stream.next(async () => {
        if (!reply && state !== feed.state) return;
        if (!(await stillValid())) return stream.close();
        const event = await forBot(now(), feed, steps, reply?.pending.linkId);
        if (!event || (steps && stream.behind)) return;
        if (reply) {
          const { pending, body } = reply;
          const { linkId, chat, agent } = event.data;
          if (
            lineOpen.bot !== mine ||
            pending.until <= Date.now() ||
            pending.chat !== chat.id ||
            pending.linkId !== linkId
          )
            return;
          stream.event("reply", { chat, linkId, agent, ...body });
        } else stream.event(event.name, event.data);
        sent = !stream.closed;
      });
      return sent;
    };
    const progress: WorkForward = async (feed, steps) => {
      if (steps && stream.behind) return false;
      const state = feed.state;
      let sent = false;
      await stream.next(() =>
        writeTransaction(ctx.db, async (db) => {
          if (state !== feed.state) return;
          if (!(await stillValid(db))) return stream.close();
          sent = await showWork(
            db,
            feed,
            (name, data) => {
              if (steps && stream.behind) return false;
              stream.event(name, data);
              return !stream.closed;
            },
            steps,
          );
        }),
      );
      return sent;
    };
    // One bot per workspace: a new connection takes the place of a lost one.
    const mine: NonNullable<typeof lineOpen.bot> = {
      instance: "",
      workFiles,
      workQuestions,
      workStopCard,
      workJobs,
      workAdd,
      workTalk,
      events: wantsEvents(request),
      prompts: wantsEvents(request) && query.get("prompts") === "1",
      live: wantsEvents(request) && query.get("live") === "1",
      approvals: wantsEvents(request) && query.get("approvals") === "1",
      files: files && enabled,
      close: () => stream.close(),
    };
    lineOpen.bot?.close();
    lineOpen.bot = mine;

    stream.next(async () => {
      // Replaced since the sign-in: this ends the stream.
      await lineSeen(ctx, credential);
      await expireWork(ctx.db);
      for (const one of await linkedChats(now())) learn(one);
      stream.event("ready", {
        heartbeatMs: lineHeartbeat.ms,
        ...(mine.files && { files: 1 }),
        ...(mine.events && { events: 1 }),
        ...(mine.live && { live: 1 }),
        ...(mine.approvals && { approvals: 1 }),
        ...(mine.prompts && { prompts: 1 }),
        ...(work && { work: 1, workEvents: 1 }),
        ...(workFiles && { workFiles: 1 }),
        ...(workQuestions && { workQuestions: 1 }),
        ...(workStopCard && { workStopCard: 1 }),
        ...(workJobs && { workJobs: 1 }),
        ...(workAdd && { workAdd: 1 }),
        ...(workTalk && { workTalk: 1 }),
        ...(workDrafts && { workDrafts: 1 }),
        chats: [...known.values()].map(({ chat }) => chat),
      });
      if (workDrafts)
        mine.drafts = {
          valid: (db) => stillValid(db).catch(() => false),
          send: stream.event,
        };
      if (work)
        await startWork(
          ctx,
          stream,
          stillValid,
          (notify) => {
            mine.answer = notify;
            if (workAdd)
              mine.added = (...about) =>
                void stream.next(() =>
                  writeTransaction(ctx.db, async (db) => {
                    if (!(await stillValid(db))) return stream.close();
                    const event = await addedEvent(db, ...about);
                    if (event) stream.event("workAdded", event);
                  }),
                );
            mine.groups = () =>
              void stream.next(() =>
                writeTransaction(ctx.db, async (db) => {
                  if (!(await stillValid(db))) return stream.close();
                  stream.event("groups", await groupList(db));
                }),
              );
          },
          undefined,
          { workFiles, workQuestions, workJobs, workAdd, workTalk },
        );
      if (work) {
        mine.progress = progress;
        for (const { work } of lineOpen.agents.values())
          if (work?.events?.state) void progress(work.events);
      }
      if (mine.events) {
        mine.forward = forward;
        for (const { feed } of lineOpen.agents.values())
          if (feed?.state) void forward(feed);
      }
      for (const member of [...known.keys()]) await send(member);
    });
    return () => {
      unsubscribe?.();
      closeDrafts(mine.drafts);
      if (lineOpen.bot !== mine) return;
      for (const { feed } of lineOpen.agents.values())
        for (const pending of feed?.asks?.values() ?? [])
          if (pending.forward === forward) delete pending.forward;
      lineOpen.bot = undefined;
      lineOpen.fileClosed.set("bot", mine.files ? Date.now() : 0);
    };
  });
}

async function agentStream(
  ctx: LineContext,
  request: Request,
  listener: Awaited<ReturnType<typeof listenerOf>>,
  stillValid: (db?: Db) => Promise<boolean>,
) {
  const query = new URL(request.url).searchParams;
  const files = wantsFiles(request);
  const enabled = filesEnabled();
  const events = files && wantsEvents(request);
  const prompts = events && query.get("prompts") === "1";
  const live = events && query.get("live") === "1";
  const approvals = events && query.get("approvals") === "1";
  const threads = events && query.get("threads") === "1";
  const work = events && wantsWork(request);
  const workEvents = work && query.get("workEvents") === "1";
  const workQuestions = work && query.get("workQuestions") === "1";
  const workStopCard = workQuestions && query.get("workStopCard") === "1";
  const workDrafts = work && query.get("workDrafts") === "1";
  const workJobs = work && query.get("workJobs") === "1";
  const workAdd = work && query.get("workAdd") === "1";
  const workTalk = work && query.get("workTalk") === "1";
  const workFiles = work && enabled && query.get("workFiles") === "1";
  const instance = query.get("instance") ?? "";
  if (!instanceId.test(instance))
    // i18n-ignore: stable agent or HTTP protocol text
    throw new LineError("input", "Name this listener: instance=<id>.");
  const { agent, person } = listener;
  const start = await startListening(ctx, listener);
  const other = lineOpen.agents.get(agent.id);
  if (other && other.instance !== instance && query.get("take") !== "1")
    // i18n-ignore: stable agent or HTTP protocol text
    throw new LineError(
      "listening",
      `Another listener is connected for @${agent.handle}.`,
      "Stop it, or take its place.",
    );
  other?.close(other.instance !== instance);

  return sse(request, stillValid, (stream) => {
    let place = start.place;
    let shown: Pick<Actor, "handle" | "name"> = agent;
    let linkId: string | null | undefined;
    let telegram: string | undefined;
    const feed: AgentFeed | undefined = events
      ? {
          agentId: agent.id,
          memberId: person.id,
          recent: [],
          ...(live && { live: new Map<string, number>() }),
          seq: 0,
          valid: () => stillValid().catch(() => false),
          stop(event, expected) {
            if (linkId === undefined || (expected && linkId !== expected))
              return false;
            stream.event("event", event);
            return !stream.closed;
          },
        }
      : undefined;
    let previousLinks: string | undefined;
    async function showLinks(db: Db) {
      const links = await workLinks(db, agent.id);
      const key = links.join(",");
      if (key !== previousLinks) {
        previousLinks = key;
        stream.event("workLinks", { links });
      }
    }
    const progress: WorkFeed | undefined = workEvents
      ? {
          agentId: agent.id,
          workStopCard,
          get agent() {
            return { handle: shown.handle, name: shown.name };
          },
          links() {
            void stream.next(() =>
              writeTransaction(ctx.db, async (db) => {
                if (!(await stillValid(db))) return stream.close();
                await showLinks(db);
              }),
            );
          },
          seq: 0,
          async control(send) {
            let sent = false;
            await stream.next(() =>
              writeTransaction(ctx.db, async (db) => {
                if (!(await stillValid(db))) return stream.close();
                sent = await send(db, (name, data) => {
                  stream.event(name, data);
                  return !stream.closed;
                });
              }),
            );
            return sent;
          },
        }
      : undefined;
    const ready = () =>
      stream.event("ready", {
        heartbeatMs: lineHeartbeat.ms,
        ...(files && enabled && { files: 1 }),
        ...(events && {
          events: 1,
          ...(live && { live: 1 }),
          ...(approvals && { approvals: 1 }),
          ...(prompts && { prompts: 1 }),
          question: 1,
          used: 1,
          sessions: 1,
          projects: 1,
          sets: 1,
        }),
        ...(work && { work: 1 }),
        ...(workEvents && { workEvents: 1 }),
        ...(workFiles && { workFiles: 1 }),
        ...(workQuestions && { workQuestions: 1 }),
        ...(workStopCard && { workStopCard: 1 }),
        ...(workJobs && { workJobs: 1 }),
        ...(workAdd && { workAdd: 1 }),
        ...(workTalk && { workTalk: 1 }),
        ...(workDrafts && { workDrafts: 1 }),
        ...(files && { linkId }),
        agent: {
          handle: shown.handle,
          name: shown.name,
          ...(files && { id: agent.id }),
        },
        person: {
          ...(files && { id: person.id }),
          ...(events && telegram && { telegram }),
          handle: person.handle,
          name: person.name,
          // An older listener would keep the language it had before.
          language:
            start.language === "ru" && query.get("ru") !== "1"
              ? "en"
              : start.language,
        },
        linked: !!linkId,
      });
    const refresh = async () => {
      const linked = await linkOfMember({ ...ctx, now: new Date() }, person.id);
      const next = linked?.link.id ?? null;
      telegram = linked?.link.chatId;
      if (linkId === next) return false;
      const initial = linkId === undefined;
      linkId = next;
      if (feed?.state && feed.state.linkId !== next) feed.state = undefined;
      if (initial || files) ready();
      return true;
    };
    const send = async () => {
      for (;;) {
        const { messages, full, scan } = await forAgent(
          ctx.db,
          listener,
          place,
          {
            events,
            live: live && lineOpen.bot?.live,
            prompts,
            threads,
            files,
            enabled,
            linkId,
            now: new Date(),
          },
        );
        if (stream.closed || !(await stillValid())) return stream.close();
        // A link change during selection invalidates the whole projection.
        if (await refresh()) continue;
        for (const { data } of messages) stream.event("message", data, data.id);
        place = scan;
        if (!full || stream.closed) return;
      }
    };
    const unsubscribe = ctx.bus?.subscribe((event) => {
      if (
        event.op === "line.link" ||
        event.op === "line.credential" ||
        event.entity === "actor" ||
        event.accessChanged
      )
        progress?.links();
      if (event.op === "relay.message") {
        if (event.actorId === person.id && event.audience?.includes(agent.id))
          stream.next(send);
      } else if (
        (event.op === "line.link" || event.op === "line.credential") &&
        event.audience?.includes(person.id)
      ) {
        stream.next(async () => {
          if (!(await stillValid())) return stream.close();
          await refresh();
        });
      } else if (
        event.accessChanged ||
        (event.entity === "actor" && [agent.id, person.id].includes(event.id))
      )
        stream.next(async () => {
          if (!(await stillValid().catch(() => false))) return stream.close();
          if (event.entity === "actor") {
            const current = await ctx.db.query.actor.findFirst({
              columns: { handle: true, name: true },
              where: (a, { eq }) => eq(a.id, agent.id),
            });
            if (current && current.handle !== shown.handle) {
              shown = current;
              if (!(await refresh())) ready();
            }
          }
        });
    });
    const mine: NonNullable<ReturnType<typeof lineOpen.agents.get>> = {
      instance,
      events,
      threads,
      feed,
      files: files && enabled,
      close(replaced?: boolean) {
        if (replaced) stream.event("replaced", {});
        stream.close();
      },
    };
    lineOpen.agents.set(agent.id, mine);
    listeningChanged(ctx.bus, listener);
    stream.next(async () => {
      if (!(await stillValid())) return stream.close();
      await refresh();
      if (workDrafts)
        mine.drafts = {
          valid: (db) => stillValid(db).catch(() => false),
          send: stream.event,
        };
      if (work)
        await startWork(
          ctx,
          stream,
          stillValid,
          (notify) => {
            mine.work = {
              events: progress,
              files: workFiles,
              questions: workQuestions,
              jobs: workJobs,
              adds: workAdd,
              talk: workTalk,
              valid: (db) => stillValid(db).catch(() => false),
              notify,
            };
          },
          agent.id,
          { workFiles, workQuestions, workJobs, workAdd, workTalk, prompts },
          progress && showLinks,
          workJobs ? send : undefined,
        );
      if (!workJobs) await send();
    });
    return () => {
      unsubscribe?.();
      closeDrafts(mine.drafts);
      if (lineOpen.agents.get(agent.id) !== mine) return;
      clearTimeout(progress?.timer);
      feed?.asks?.clear();
      lineOpen.agents.delete(agent.id);
      lineOpen.fileClosed.set(agent.id, mine.files ? Date.now() : 0);
      listeningChanged(ctx.bus, listener);
    };
  });
}
