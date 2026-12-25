import { createFileRoute } from "@tanstack/react-router";
import {
  authenticateTokenRecord,
  type Envelope,
  normalizeOpError,
  OpError,
  readPulse,
  requireAccess,
} from "@zack/core";
import { getSessionCookie } from "better-auth/cookies";
import { sessionIdentity } from "../../../server/auth.server";
import { isApiToken, oauthActor } from "../../../server/oauth.server";
import { configuredOrigin } from "../../../server/relay.server";
import { getRuntime } from "../../../server/runtime.server";

const noStore = { "cache-control": "no-store" };

export const Route = createFileRoute("/api/v1/pulse")({
  server: {
    handlers: {
      GET: async ({ request }) => {
        try {
          const { db } = await getRuntime();
          const header = request.headers.get("authorization");
          const [, scheme, token] =
            /^(Bearer|DPoP) (\S+)$/i.exec(header ?? "") ?? [];
          let actor = null;
          let scopes: readonly string[] | undefined;
          let connectionId: string | undefined;
          if (header !== null) {
            if (!token)
              // i18n-ignore: stable HTTP protocol text
              throw new OpError("unauthorized", "Sign in first.");
            if (scheme.toLowerCase() === "bearer" && isApiToken(token)) {
              actor =
                (await authenticateTokenRecord(db, token, null))?.actor ?? null;
            } else {
              const connected = await oauthActor(request, new Date(), false);
              actor = connected?.actor ?? null;
              scopes = connected?.scopes;
              connectionId = connected?.connectionId;
            }
          } else if (getSessionCookie(request.headers)) {
            const origin = request.headers.get("origin");
            if (origin && origin !== configuredOrigin())
              // i18n-ignore: stable HTTP protocol text
              throw new OpError("forbidden", "Origin is not allowed.");
            actor =
              (await sessionIdentity(request.headers, true, true))?.actor ??
              null;
          }
          if (!actor || actor.disabledAt || actor.removedAt)
            // i18n-ignore: stable HTTP protocol text
            throw new OpError("unauthorized", "Sign in first.");
          requireAccess({ scopes }, "pulse", "read");
          const data = await readPulse({
            db,
            actor,
            connectionId,
            now: new Date(),
          });
          return Response.json(
            { ok: true, data } satisfies Envelope<typeof data>,
            {
              headers: noStore,
            },
          );
        } catch (error) {
          const { code, message, hint } = normalizeOpError(error);
          return Response.json(
            {
              ok: false,
              error: { code, message, hint },
            } satisfies Envelope<never>,
            {
              status:
                code === "unauthorized"
                  ? 401
                  : code === "forbidden"
                    ? 403
                    : 500,
              headers: noStore,
            },
          );
        }
      },
    },
  },
});
