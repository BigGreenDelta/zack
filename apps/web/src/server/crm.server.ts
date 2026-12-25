import {
  archiveCrmContact,
  authenticateToken,
  authenticateTokenRecord,
  createCrmContact,
  type Db,
  type Envelope,
  type ErrorCode,
  getCrmContact,
  listCrmContacts,
  logCrmInteraction,
  normalizeOpError,
  type OpContext,
  OpError,
  readAs,
  requireAccess,
  updateCrmContact,
} from "@zack/core";
import { getSessionCookie } from "better-auth/cookies";
import { z } from "zod";
import { sessionIdentity } from "./auth.server";
import { boundedBody } from "./http.server";
import { connectedAgent, isApiToken, oauthActor } from "./oauth.server";
import { configuredOrigin, type RelayRuntime } from "./relay.server";
import { getRuntime } from "./runtime.server";

const status: Record<ErrorCode, number> = {
  unauthorized: 401,
  forbidden: 403,
  area_disabled: 403,
  validation: 422,
  conflict: 409,
  not_found: 404,
  internal: 500,
};
const noStore = { "cache-control": "no-store" };
const unauthorized = () =>
  // i18n-ignore: stable HTTP protocol text
  new OpError("unauthorized", "Sign in first.");
function ok<T>(data: T, status = 200) {
  return Response.json({ ok: true, data } satisfies Envelope<T>, {
    status,
    headers: noStore,
  });
}

async function identify(request: Request, db: Db, isWrite: boolean) {
  const header = request.headers.get("authorization");
  const [, scheme, token] = /^(Bearer|DPoP) (\S+)$/i.exec(header ?? "") ?? [];
  let actor = null;
  let scopes: OpContext["scopes"];
  let connectionId: OpContext["connectionId"];
  let currentScopes: OpContext["currentScopes"];
  let revalidateCredential: OpContext["revalidateCredential"];
  if (header !== null) {
    if (!token) throw unauthorized();
    if (isApiToken(token)) {
      if (scheme.toLowerCase() !== "bearer") throw unauthorized();
      actor = (
        await authenticateTokenRecord(db, token, isWrite ? new Date() : null)
      )?.actor;
      revalidateCredential = (tx) => authenticateToken(tx, token, null);
    } else {
      const connected = await oauthActor(request, new Date(), isWrite);
      if (connected) {
        actor = connected.actor;
        scopes = connected.scopes;
        connectionId = connected.connectionId;
        revalidateCredential = async (tx) =>
          (await oauthActor(request, new Date(), false, tx))?.actor ?? null;
        currentScopes = async (tx) =>
          (await connectedAgent(tx, connected.connectionId))?.scopes ?? null;
      }
    }
  } else if (getSessionCookie(request.headers)) {
    const origin = request.headers.get("origin");
    if (origin !== null && origin !== configuredOrigin())
      // i18n-ignore: stable HTTP protocol text
      throw new OpError("forbidden", "Origin is not allowed.");
    const session = await sessionIdentity(request.headers, true, !isWrite);
    actor = session?.actor;
    revalidateCredential = session?.revalidateCredential;
  }
  if (!actor || actor.disabledAt || actor.removedAt) throw unauthorized();
  const source = request.headers.get("x-zack-via");
  const via: OpContext["via"] =
    header === null
      ? "ui"
      : source === "cli"
        ? "cli"
        : source === "mcp" || source === "mcp-readonly"
          ? "mcp"
          : "api";
  return {
    actor,
    via,
    scopes,
    connectionId,
    currentScopes,
    revalidateCredential,
    readonly: source === "mcp-readonly",
  };
}

async function body(request: Request) {
  if (
    !/^application\/json\s*(;|$)/i.test(
      request.headers.get("content-type") ?? "",
    )
  )
    throw new OpError(
      "validation",
      // i18n-ignore: stable HTTP protocol text
      "Send JSON (content-type: application/json).",
    );
  const bytes = await boundedBody(request, 64 * 1024);
  try {
    const value = JSON.parse(bytes.toString("utf8"));
    if (value && typeof value === "object" && !Array.isArray(value))
      return value;
  } catch {}
  // i18n-ignore: stable HTTP protocol text
  throw new OpError("validation", "Send a JSON object.");
}

const byId = z.strictObject({ id: z.uuid() });
const archive = byId.extend({ archived: z.boolean() });

export function createCrmHandler(runtime: () => Promise<RelayRuntime>) {
  return async function crm(request: Request, path: string) {
    try {
      const { db, bus, push, background } = await runtime();
      const isWrite = request.method === "POST";
      const identity = await identify(request, db, isWrite);
      // The "write" operation kind requires the zack:work access level.
      requireAccess(identity, "crm", isWrite ? "write" : "read");
      const ctx: OpContext = {
        db,
        bus,
        push,
        background,
        ...identity,
        origin: configuredOrigin(),
        now: new Date(),
        clock: () => new Date(),
      };
      const query = Object.fromEntries(new URL(request.url).searchParams);
      switch (`${request.method} ${path.replace(/^\/+|\/+$/g, "")}`) {
        case "GET contacts": {
          const { includeArchived, ...filters } = query;
          return ok(
            await readAs(ctx, (db) =>
              listCrmContacts(
                { ...ctx, db },
                {
                  ...filters,
                  includeArchived:
                    z
                      .enum(["true", "false"])
                      .optional()
                      .parse(includeArchived) === "true",
                },
              ),
            ),
          );
        }
        case "GET contact":
          return ok(
            await readAs(ctx, (db) =>
              getCrmContact({ ...ctx, db }, byId.parse(query).id),
            ),
          );
        case "POST contacts":
          return ok(await createCrmContact(ctx, await body(request)), 201);
        case "POST contact-update": {
          const { id, ...patch } = await body(request);
          return ok(await updateCrmContact(ctx, id, patch));
        }
        case "POST contact-archive": {
          const { id, archived } = archive.parse(await body(request));
          if (archived) requireAccess(identity, "crm.archive", "destructive");
          return ok(await archiveCrmContact(ctx, id, archived));
        }
        case "POST interaction":
          return ok(await logCrmInteraction(ctx, await body(request)), 201);
        default:
          // i18n-ignore: stable HTTP protocol text
          throw new OpError("not_found", "Unknown CRM endpoint.");
      }
    } catch (error) {
      const { code, message, hint } = normalizeOpError(error);
      return Response.json(
        { ok: false, error: { code, message, hint } } satisfies Envelope<never>,
        {
          status: status[code],
          headers:
            code === "unauthorized"
              ? // i18n-ignore: stable HTTP protocol text
                { ...noStore, "www-authenticate": 'Bearer realm="zack"' }
              : noStore,
        },
      );
    }
  };
}
export const crm = createCrmHandler(getRuntime);
