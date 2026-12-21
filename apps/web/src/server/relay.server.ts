import {
  type Actor,
  authenticateTokenRecord,
  type Db,
  type Envelope,
  type ErrorCode,
  type EventBus,
  type LiveEvent,
  normalizeOpError,
  type OpContext,
  OpError,
  requireAccess,
} from "@zack/core";
import { getSessionCookie } from "better-auth/cookies";
import { eq } from "drizzle-orm";
import { actor as actorTable } from "../../../../packages/core/src/db/schema";
import {
  canSeeChannel,
  listRelayChannels,
  listRelayMessages,
  type RelayContext,
  type RelayMessage,
  readRelayMessage,
  relayBacklog,
  relayPageLimit,
  resolveRelayTarget,
  sendRelayMessage,
} from "../../../../packages/core/src/relay";
import { sessionIdentity } from "./auth.server";
import { isApiToken, oauthActor } from "./oauth.server";
import { getRuntime } from "./runtime.server";

/**
 * The relay over HTTPS: `/api/v1/relay/send`, `/channels`, `/messages` and
 * `/stream` (SSE). Every client opens the connection outward, so an agent on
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

function configuredOrigin() {
  const configured =
    process.env.BETTER_AUTH_URL ??
    (process.env.NODE_ENV === "development"
      ? "http://localhost:4310"
      : undefined);
  return configured ? URL.parse(configured)?.origin : undefined;
}

async function identify(request: Request, db: Db): Promise<Identity> {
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
      const record = await authenticateTokenRecord(db, token);
      if (record)
        identity = {
          actor: record.actor,
          stillValid: async () =>
            (await authenticateTokenRecord(db, token, null))?.actor.id ===
            record.actor.id,
        };
    } else if (token) {
      const connected = await oauthActor(request, new Date(), true);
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

// Each message is read once for all listeners, then checked per listener.
const recent = new Map<string, Promise<RelayMessage | null>>();
function lookup(db: Db, id: string) {
  let found = recent.get(id);
  if (!found) {
    found = readRelayMessage({ db }, null, id).catch(() => null);
    recent.set(id, found);
    if (recent.size > 256) recent.delete(recent.keys().next().value as string);
  }
  return found;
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
      const url = new URL(request.url);
      const query = (name: string) => text(url.searchParams.get(name));
      const route = `${request.method} ${path.replace(/^\/+|\/+$/g, "")}`;
      switch (route) {
        case "POST send": {
          requireAccess(who, "relay send", "write");
          const input = await jsonBody(request);
          const message = await sendRelayMessage(ctx, {
            to: text(input.to),
            channel: text(input.channel),
            task:
              typeof input.task === "number" ? input.task : text(input.task),
            body: input.body,
            replyToId: text(input.replyToId),
            metadata: input.metadata,
          });
          return ok(message, 201);
        }
        case "GET channels": {
          requireAccess(who, "relay channels", "read");
          const result = await listRelayChannels(ctx);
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
            await listRelayMessages(ctx, {
              channel: query("channel"),
              with: query("with"),
              since: query("since"),
              before: query("before"),
              limit: Number(query("limit") ?? 50),
            }),
          );
        }
        case "POST messages": {
          requireAccess(who, "relay messages", "read");
          const input = await jsonBody(request);
          return ok(
            await listRelayMessages(ctx, {
              channel: text(input.channel),
              with: text(input.with),
              since: text(input.since),
              before: text(input.before),
              limit: typeof input.limit === "number" ? input.limit : 50,
            }),
          );
        }
        case "GET stream": {
          requireAccess(who, "relay stream", "read");
          return await stream(request, deps, ctx, who, {
            channel: query("channel"),
            with: query("with"),
            from: query("from"),
            since: query("since") ?? text(request.headers.get("last-event-id")),
          });
        }
        default:
          throw new OpError(
            "not_found",
            // i18n-ignore: stable agent or HTTP protocol text
            "Unknown relay endpoint.",
            // i18n-ignore: stable agent or HTTP protocol text
            "Use POST /api/v1/relay/send, GET /channels, /messages or /stream.",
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
          await resolveRelayTarget(ctx, {
            to: filter.with,
            channel: filter.with ? undefined : filter.channel,
          })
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
    const [row] = await ctx.db
      .select({ id: actorTable.id })
      .from(actorTable)
      .where(
        eq(actorTable.handle, filter.from.replace(/^@/, "").toLowerCase()),
      );
    if (!row)
      // i18n-ignore: stable agent or HTTP protocol text
      throw new OpError(
        "not_found",
        `@${filter.from.replace(/^@/, "")} not found.`,
      );
    fromId = row.id;
  }
  const me = ctx.actor.id;
  const wanted = (message: RelayMessage) =>
    canSeeChannel(me, message.channel) &&
    (!channel || message.channel === channel) &&
    (!fromId || message.sender.id === fromId);

  // Subscribe before reading the backlog: a message committed between the
  // backlog query and the subscription would otherwise be skipped for good
  // once a later message moves the client's cursor past it. Events arriving
  // meanwhile wait in `buffered` until the backlog is out.
  let live: ((event: LiveEvent) => void) | null = null;
  const buffered: string[] = [];
  const unsubscribe = deps.bus?.subscribe((event: LiveEvent) => {
    if (event.entity !== "relay") return;
    if (live) live(event);
    else buffered.push(event.id);
  });
  let backlog: RelayMessage[] = [];
  let truncated = false;
  try {
    if (filter.since)
      ({ backlog, truncated } = await readBacklog(ctx, filter.since, {
        channel,
        senderId: fromId,
      }));
  } catch (error) {
    unsubscribe?.();
    throw error;
  }

  const encoder = new TextEncoder();
  let cleanup = () => {};
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      let closed = false;
      const delivered = new Set<string>();
      const send = (chunk: string) => {
        if (closed) return;
        // A reader that stopped reading is dropped, not buffered forever.
        if (controller.desiredSize !== null && controller.desiredSize < -100)
          return abort();
        controller.enqueue(encoder.encode(chunk));
      };
      /** The message's SSE frame, once per message and listener; else "". */
      const frame = (message: RelayMessage) => {
        if (delivered.has(message.id) || !wanted(message)) return "";
        delivered.add(message.id);
        if (delivered.size > 1000)
          delivered.delete(delivered.values().next().value as string);
        return `id: ${message.id}\ndata: ${JSON.stringify(message)}\n\n`;
      };
      const deliver = (message: RelayMessage) => {
        const chunk = frame(message);
        if (chunk) send(chunk);
      };
      // Messages are read in order, so a burst arrives in the order it was written.
      let queue = Promise.resolve();
      const enqueue = (id: string) => {
        if (closed) return;
        queue = queue
          .then(() => lookup(deps.db, id))
          .then((message) => {
            if (message) deliver(message);
          });
      };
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
      send(
        `event: ready\ndata: ${JSON.stringify({
          me: {
            id: ctx.actor.id,
            handle: ctx.actor.handle,
            name: ctx.actor.name,
            kind: ctx.actor.kind,
          },
          channel,
          heartbeatMs: relayHeartbeatMs,
        })}\n\n`,
      );
      // The backlog first, oldest first; then what arrived while it was read
      // (a message in both is sent once); then live.
      // One chunk: the backlog must not trip the slow-reader guard in send.
      const missed = backlog.map(frame).join("");
      if (missed) send(missed);
      if (truncated)
        // More than one stream's worth was missed: end here, and the client
        // reconnects from the last id it received to read the rest. Sending
        // newer live messages now would move its cursor past the gap.
        return abort();
      for (const id of buffered.splice(0)) enqueue(id);
      live = (event) => enqueue(event.id);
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
  since: string,
  filter: { channel: string | null; senderId: string | null },
) {
  const backlog: RelayMessage[] = [];
  let cursor = since;
  for (;;) {
    const limit = Math.min(relayPageLimit, relayBacklogCap - backlog.length);
    // The filters are in the query, so the last row is the last one sent:
    // a client that reconnects from it resumes exactly there.
    const page = await relayBacklog(ctx, { since: cursor, ...filter, limit });
    backlog.push(...page);
    if (page.length < limit) return { backlog, truncated: false };
    if (backlog.length >= relayBacklogCap) return { backlog, truncated: true };
    cursor = page[page.length - 1].id;
  }
}

export const relay = createRelayHandler(getRuntime);
