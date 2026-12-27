import {
  type Actor,
  authenticateTokenRecord,
  type Db,
  type Envelope,
  type ErrorCode,
  type EventBus,
  normalizeOpError,
  type OpContext,
  OpError,
  readAs,
  requireAccess,
} from "@zack/core";
import { getSessionCookie } from "better-auth/cookies";
import {
  agentIdFor,
  relayIdentity,
} from "../../../../packages/core/src/agent-handles";
import {
  canSeeChannel,
  listRelayChannels,
  listRelayMessages,
  listRelayUnread,
  markRelayRead,
  type RelayContext,
  type RelayCursor,
  type RelayMessage,
  relayBacklog,
  relayPageLimit,
  relayTail,
  resolveRelayTarget,
  sendRelayMessage,
} from "../../../../packages/core/src/relay";
import { sessionIdentity } from "./auth.server";
import { isApiToken, oauthActor } from "./oauth.server";
import { getRuntime } from "./runtime.server";

/**
 * The relay over HTTPS: `/api/v1/relay/send`, `/channels`, `/messages`,
 * `/unread`, `/read` and `/stream` (SSE). Every client opens the connection outward, so an agent on
 * a laptop, a VPS or in a container reaches the others with no open port.
 * Authentication is Zack's own: a `zk_` token or an agent connection's
 * OAuth token as Bearer, or the browser session.
 */

export type RelayRuntime = {
  db: Db;
  bus?: EventBus;
  push?: OpContext["push"];
  background?: OpContext["background"];
};

type Identity = {
  actor: Actor;
  scopes?: readonly string[];
  connectionId?: string;
  readonly: boolean;
  via: OpContext["via"];
  /** Is the credential still good, for the same actor? Checked on every heartbeat. */
  stillValid: () => Promise<boolean>;
};

const statusOf: Record<ErrorCode, number> = {
  unauthorized: 401,
  forbidden: 403,
  area_disabled: 403,
  not_found: 404,
  conflict: 409,
  validation: 422,
  internal: 500,
};
const noStore = { "cache-control": "no-store" };
export const relayHeartbeatMs = 20_000;

function ok<T>(data: T, status = 200) {
  return Response.json({ ok: true, data } satisfies Envelope<T>, {
    status,
    headers: noStore,
  });
}

function failure(error: unknown) {
  const { code, message, hint } = normalizeOpError(error);
  if (code === "internal")
    console.error(
      "Zack relay request failed.",
      error instanceof Error ? error.name : "",
    );
  return Response.json(
    { ok: false, error: { code, message, hint } } satisfies Envelope<never>,
    {
      status: statusOf[code],
      headers:
        code === "unauthorized"
          ? { ...noStore, "www-authenticate": 'Bearer realm="zack"' }
          : noStore,
    },
  );
}

export function configuredOrigin() {
  const configured =
    process.env.BETTER_AUTH_URL ??
    (process.env.NODE_ENV === "development"
      ? "http://localhost:4310"
      : undefined);
  return configured ? URL.parse(configured)?.origin : undefined;
}

export async function identify(
  request: Request,
  db: Db,
  touch = true,
  /** Inside a write, every read stays on its connection. */
  transaction?: Db,
): Promise<Identity> {
  const header = request.headers.get("authorization");
  const [, scheme, token] = /^(Bearer|DPoP) (\S+)$/i.exec(header ?? "") ?? [];
  const via = header
    ? ((["cli", "mcp"] as const).find(
        (v) => v === request.headers.get("x-zack-via"),
      ) ?? "api")
    : "ui";
  let identity: Omit<Identity, "via" | "readonly"> | null = null;
  if (header) {
    if (token && scheme.toLowerCase() === "bearer" && isApiToken(token)) {
      const record = await authenticateTokenRecord(
        db,
        token,
        touch ? new Date() : null,
      );
      if (record)
        identity = {
          actor: record.actor,
          stillValid: async () =>
            (await authenticateTokenRecord(db, token, null))?.actor.id ===
            record.actor.id,
        };
    } else if (token) {
      const connected = await oauthActor(
        request,
        new Date(),
        touch,
        transaction,
      );
      if (connected)
        identity = {
          actor: connected.actor,
          scopes: connected.scopes,
          connectionId: connected.connectionId,
          stillValid: async () =>
            (await oauthActor(request, new Date(), false))?.actor.id ===
            connected.actor.id,
        };
    }
  } else {
    const origin = request.headers.get("origin");
    if (origin && origin !== configuredOrigin())
      // i18n-ignore: stable agent or HTTP protocol text
      throw new OpError("forbidden", "Origin is not allowed.");
    // No cookie, no session: answer without asking Better Auth.
    const session = getSessionCookie(request.headers)
      ? await sessionIdentity(request.headers)
      : null;
    if (session)
      identity = {
        actor: session.actor,
        stillValid: async () =>
          (await session.revalidateCredential(db))?.id === session.actor.id,
      };
  }
  if (!identity)
    throw new OpError(
      "unauthorized",
      // i18n-ignore: stable agent or HTTP protocol text
      "Sign in or supply a valid Zack token.",
      // i18n-ignore: stable agent or HTTP protocol text
      "Run zack login (or zack connect), then try again.",
    );
  if (identity.actor.disabledAt || identity.actor.removedAt)
    // i18n-ignore: stable agent or HTTP protocol text
    throw new OpError("forbidden", "This actor is disabled.");
  return {
    ...identity,
    via,
    readonly: !!header && request.headers.get("x-zack-via") === "mcp-readonly",
  };
}

async function jsonBody(request: Request) {
  const type = request.headers.get("content-type") ?? "";
  if (!/^application\/json\b/i.test(type))
    // i18n-ignore: stable agent or HTTP protocol text
    throw new OpError(
      "validation",
      "Send JSON (content-type: application/json).",
    );
  const text = await request.text();
  if (text.length > 16 * 1024)
    // i18n-ignore: stable agent or HTTP protocol text
    throw new OpError("validation", "Request body exceeds the allowed size.");
  try {
    const value = JSON.parse(text || "{}");
    if (value && typeof value === "object" && !Array.isArray(value))
      return value as Record<string, unknown>;
  } catch {}
  // i18n-ignore: stable agent or HTTP protocol text
  throw new OpError("validation", "Send a JSON object.");
}

const text = (value: unknown) =>
  typeof value === "string" && value ? value : undefined;

/** Actors with a relay stream open on this server, for the "listening" hint. */
const listening = new Map<string, number>();
function listen(actorId: string) {
  listening.set(actorId, (listening.get(actorId) ?? 0) + 1);
  return () => {
    const left = (listening.get(actorId) ?? 1) - 1;
    if (left > 0) listening.set(actorId, left);
    else listening.delete(actorId);
  };
}

export function createRelayHandler(runtime: () => Promise<RelayRuntime>) {
  return async function relay(request: Request, path: string) {
    try {
      const deps = await runtime();
      const who = await identify(request, deps.db);
      const ctx: RelayContext = {
        db: deps.db,
        bus: deps.bus,
        push: deps.push,
        background: deps.background,
        actor: who.actor,
        via: who.via,
        connectionId: who.connectionId,
        now: new Date(),
      };
      // Every read of a chat has the reader's own rights.
      const own = <T>(run: (ctx: RelayContext) => Promise<T>) =>
        readAs(ctx, (db) => run({ ...ctx, db }));
      const url = new URL(request.url);
      const query = (name: string) => text(url.searchParams.get(name));
      const route = `${request.method} ${path.replace(/^\/+|\/+$/g, "")}`;
      switch (route) {
        case "POST send": {
          requireAccess(who, "relay send", "write");
          const input = await jsonBody(request);
          const to = {
            to: text(input.to),
            channel: text(input.channel),
            task:
              typeof input.task === "number" ? input.task : text(input.task),
          };
          await own((ctx) => resolveRelayTarget(ctx, to));
          const message = await sendRelayMessage(ctx, {
            ...to,
            body: input.body,
            replyToId: text(input.replyToId),
            metadata: input.metadata,
          });
          return ok(message, 201);
        }
        case "GET channels": {
          requireAccess(who, "relay channels", "read");
          const result = await own(listRelayChannels);
          return ok({
            ...result,
            actors: result.actors.map((a) => ({
              ...a,
              listening: listening.has(a.id),
            })),
          });
        }
        case "GET messages": {
          requireAccess(who, "relay messages", "read");
          return ok(
            await own((ctx) =>
              listRelayMessages(ctx, {
                channel: query("channel"),
                with: query("with"),
                since: query("since"),
                before: query("before"),
                limit: Number(query("limit") ?? 50),
              }),
            ),
          );
        }
        case "POST messages": {
          requireAccess(who, "relay messages", "read");
          const input = await jsonBody(request);
          return ok(
            await own((ctx) =>
              listRelayMessages(ctx, {
                channel: text(input.channel),
                with: text(input.with),
                since: text(input.since),
                before: text(input.before),
                limit: typeof input.limit === "number" ? input.limit : 50,
              }),
            ),
          );
        }
        case "GET unread": {
          requireAccess(who, "relay unread", "read");
          return ok({ unread: await own(async (ctx) => listRelayUnread(ctx)) });
        }
        case "POST read": {
          requireAccess(who, "relay read", "write");
          const input = await jsonBody(request);
          return ok(await markRelayRead(ctx, input.messageIds));
        }
        case "GET stream": {
          requireAccess(who, "relay stream", "read");
          return await stream(request, deps, ctx, who, {
            channel: query("channel"),
            with: query("with"),
            from: query("from"),
            since: query("since"),
          });
        }
        default:
          throw new OpError(
            "not_found",
            // i18n-ignore: stable agent or HTTP protocol text
            "Unknown relay endpoint.",
            // i18n-ignore: stable agent or HTTP protocol text
            "Use POST /api/v1/relay/send or /read, GET /channels, /messages, /unread or /stream.",
          );
      }
    } catch (error) {
      return failure(error);
    }
  };
}

async function stream(
  request: Request,
  deps: RelayRuntime,
  ctx: RelayContext,
  who: Identity,
  filter: { channel?: string; with?: string; from?: string; since?: string },
) {
  const channel =
    filter.channel || filter.with
      ? (
          await readAs(ctx, (db) =>
            resolveRelayTarget(
              { ...ctx, db },
              {
                to: filter.with,
                channel: filter.with ? undefined : filter.channel,
              },
            ),
          )
        ).channel
      : null;
  if (channel && !canSeeChannel(ctx.actor.id, channel))
    // i18n-ignore: stable agent or HTTP protocol text
    throw new OpError(
      "forbidden",
      "This conversation is private to its two participants.",
    );
  let fromId: string | null = null;
  if (filter.from) {
    const id = await agentIdFor(
      ctx.db,
      filter.from.replace(/^@/, "").toLowerCase(),
    );
    if (!id)
      // i18n-ignore: stable agent or HTTP protocol text
      throw new OpError(
        "not_found",
        `@${filter.from.replace(/^@/, "")} not found.`,
      );
    fromId = id;
  }
  const me = ctx.actor.id;
  const wanted = (message: RelayMessage) =>
    canSeeChannel(me, message.channel) &&
    (!channel || message.channel === channel) &&
    (!fromId || message.sender.id === fromId);

  // Establish the starting cursor before subscribing, then catch up from
  // it after subscribing. Commits in either gap are included. Bus events
  // are wakeups only: their publication order is independent of commit order.
  let cursor = await readAs(ctx, (db) =>
    relayTail(
      { ...ctx, db },
      text(request.headers.get("last-event-id")),
      filter.since,
    ),
  );
  const filters = { channel, senderId: fromId };
  // A room listener decides which mentions to answer. Send only its own
  // current names, including changes while the stream stays open.
  let shown = await relayIdentity(ctx.db, me);
  let changed = false;
  let pending = false;
  let wake: (() => void) | undefined;
  const unsubscribe = deps.bus?.subscribe((event) => {
    if (event.entity === "actor") changed = true;
    else if (event.op !== "relay.message") return;
    pending = true;
    wake?.();
  });
  let initial: Awaited<ReturnType<typeof readBacklog>>;
  try {
    initial = await readBacklog(ctx, cursor, filters);
  } catch (error) {
    unsubscribe?.();
    throw error;
  }

  const encoder = new TextEncoder();
  let cleanup = () => {};
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      let closed = false;
      const send = (chunk: string) => {
        if (closed) return;
        // A reader that stopped reading is dropped, not buffered forever.
        if (controller.desiredSize !== null && controller.desiredSize < -100)
          return abort();
        controller.enqueue(encoder.encode(chunk));
      };
      // Send a page as one chunk so replay does not trip the slow-reader
      // guard. A capped replay reconnects from its final frame before live.
      const deliver = ({ backlog, truncated }: typeof initial) => {
        let chunk = "";
        for (const message of backlog) {
          if (!wanted(message)) continue;
          chunk += `id: ${message.createdAt}|${message.id}\ndata: ${JSON.stringify(message)}\n\n`;
          cursor = { createdAt: message.createdAt, id: message.id };
        }
        if (chunk) send(chunk);
        if (truncated) abort();
      };
      const ready = () =>
        send(
          `event: ready\ndata: ${JSON.stringify({ me: shown, channel, heartbeatMs: relayHeartbeatMs })}\n\n`,
        );
      // Only one drain may advance the cursor. A burst needs at most one
      // further read for everything committed while a read was in flight.
      async function drain() {
        wake = undefined;
        while (pending && !closed) {
          pending = false;
          if (changed) {
            changed = false;
            const next = await relayIdentity(ctx.db, me);
            if (JSON.stringify(next) !== JSON.stringify(shown)) {
              shown = next;
              ready();
            }
          }
          deliver(await readBacklog(ctx, cursor, filters));
        }
        wake = schedule;
      }
      function schedule() {
        void drain().catch(abort);
      }
      const unlisten = listen(me);
      const timer = setInterval(async () => {
        if (closed) return;
        const valid = await who.stillValid().catch(() => false);
        if (!valid) abort();
        else send(": heartbeat\n\n");
      }, relayHeartbeatMs);
      timer.unref?.();
      function abort() {
        if (closed) return;
        cleanup();
        try {
          controller.close();
        } catch {}
      }
      cleanup = () => {
        closed = true;
        clearInterval(timer);
        unsubscribe?.();
        unlisten();
        request.signal.removeEventListener("abort", abort);
      };
      if (request.signal.aborted) return abort();
      request.signal.addEventListener("abort", abort, { once: true });
      send("retry: 3000\n\n");
      ready();
      deliver(initial);
      if (!closed) schedule();
    },
    cancel() {
      cleanup();
    },
  });
  return new Response(body, {
    headers: {
      "content-type": "text/event-stream; charset=utf-8",
      "cache-control": "no-cache, no-transform",
      "x-accel-buffering": "no",
    },
  });
}

/** At most this many missed messages replay on one connection. */
export const relayBacklogCap = 500;

/** Every message after `since`, oldest first, paged up to the cap. */
async function readBacklog(
  ctx: RelayContext,
  since: RelayCursor,
  filter: { channel: string | null; senderId: string | null },
) {
  const backlog: RelayMessage[] = [];
  let cursor = since;
  for (;;) {
    const limit = Math.min(relayPageLimit, relayBacklogCap - backlog.length);
    // The filters are in the query, so the last row is the last one sent:
    // a client that reconnects from it resumes exactly there.
    const page = await readAs(ctx, (db) =>
      relayBacklog({ ...ctx, db }, { since: cursor, ...filter, limit }),
    );
    backlog.push(...page);
    if (page.length < limit) return { backlog, truncated: false };
    if (backlog.length >= relayBacklogCap) return { backlog, truncated: true };
    cursor = page[page.length - 1];
  }
}

export const relay = createRelayHandler(getRuntime);
