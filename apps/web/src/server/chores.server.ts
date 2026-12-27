import { setTimeout as sleep } from "node:timers/promises";
import {
  authenticateTokenRecord,
  normalizeOpError,
  OpError,
  permits,
  writeTransaction,
} from "@zack/core";
import { z } from "zod";
import { fileAnswered } from "../../../../packages/core/src/chores/filing";
import {
  answerChore,
  findChore,
  listen,
  nextChore,
} from "../../../../packages/core/src/chores/queue";
import { boundedBody } from "./http.server";
import { oauthActor } from "./oauth.server";
import { identify, type RelayRuntime } from "./relay.server";
import { getRuntime } from "./runtime.server";

const next = z.strictObject({
  programs: z.array(z.string().max(40)).max(10),
  wait: z.number().int().min(0).max(25).default(0),
});
const answer = z.strictObject({ text: z.string() });
const failed = z.strictObject({
  reason: z.enum(["limit", "signed_out", "program", "timeout", "stopped"]),
  until: z.iso.datetime({ offset: true }).optional(),
});
const headers = { "cache-control": "no-store" };
const empty = (status: number) => new Response(null, { status, headers });

/** Listener protocol uses plain JSON and empty 204/409 responses. No request
 * material or validation detail goes into logs or error bodies. */
export function createChoreHandler(runtime: () => Promise<RelayRuntime>) {
  const polls = new Map<string, AbortController>();
  return async (request: Request, path: string) => {
    let cleanup: (() => void) | undefined;
    try {
      if (request.method !== "POST") return empty(405);
      const route = /^([0-9a-f-]{36})\/(answer|failed)$/.exec(path);
      if (path !== "next" && (!route || !z.uuid().safeParse(route[1]).success))
        return empty(404);
      if (
        !/^application\/json\b/i.test(request.headers.get("content-type") ?? "")
      )
        return empty(415);
      const { db, bus } = await runtime();
      const identity = await identify(request, db);
      if (identity.actor.kind !== "agent" || identity.via === "ui")
        return empty(403);
      const body = JSON.parse(
        (await boundedBody(request, 512 * 1024)).toString("utf8"),
      );
      const poll = route ? null : next.parse(body);
      const reply = route
        ? (route[2] === "answer" ? answer : failed).parse(body)
        : null;
      const end = Date.now() + (poll?.wait ?? 0) * 1000;
      const idle = { idle: true, again: 600 };
      if (
        poll &&
        (identity.readonly ||
          !permits(identity.scopes, { kind: "write" }) ||
          !poll.programs.includes("claude") ||
          !(await listen(db, identity.actor, identity.connectionId ?? null)))
      )
        return Response.json(idle, { headers });
      let signal = request.signal;
      // A 204 would make two listeners immediately displace each other again.
      const superseded = () =>
        poll?.wait
          ? Response.json({ idle: true, again: poll.wait }, { headers })
          : empty(204);
      if (poll) {
        const id = identity.actor.id;
        const current = new AbortController();
        polls.get(id)?.abort();
        polls.set(id, current);
        signal = AbortSignal.any([signal, current.signal]);
        cleanup = () => {
          if (polls.get(id) === current) polls.delete(id);
        };
      }
      const claim = (candidate: string | null) =>
        writeTransaction(db, async (tx) => {
          const now = new Date();
          const credential = identity.connectionId
            ? await oauthActor(request, now, false, tx)
            : await authenticateTokenRecord(
                tx,
                (request.headers.get("authorization") ?? "").slice(7),
                null,
              );
          if (
            !credential ||
            credential.actor.id !== identity.actor.id ||
            credential.actor.disabledAt ||
            credential.actor.removedAt
          )
            throw new OpError("unauthorized", "Sign in again.");
          const scopes = "scopes" in credential ? credential.scopes : undefined;
          if (identity.readonly || !permits(scopes, { kind: "write" }))
            return poll ? idle : null;
          if (reply && route)
            return answerChore(
              tx,
              credential.actor,
              route[1],
              reply,
              now,
              request.headers.get("x-zack-chore-round") === "1",
            );
          if (signal.aborted) return null;
          return candidate
            ? nextChore(tx, credential.actor, candidate, now)
            : null;
        });
      for (;;) {
        const candidate = poll ? await findChore(db, identity.actor) : null;
        if (poll && signal.aborted) return superseded();
        const result = route || candidate ? await claim(candidate) : null;
        // The answer is safe. The minute tick files it if this fails.
        if (route && result) await fileAnswered(db, bus).catch(() => undefined);
        if (result) return Response.json(result, { headers });
        if (route) return empty(409);
        const remaining = end - Date.now();
        if (signal.aborted) return superseded();
        if (remaining <= 0) return empty(204);
        await sleep(Math.min(1000, remaining), undefined, { signal }).catch(
          () => undefined,
        );
        if (signal.aborted) return superseded();
      }
    } catch (error) {
      if (error instanceof SyntaxError || error instanceof z.ZodError)
        return empty(422);
      const { code } = normalizeOpError(error);
      return empty(
        code === "unauthorized"
          ? 401
          : code === "forbidden"
            ? 403
            : code === "validation"
              ? 422
              : 500,
      );
    } finally {
      cleanup?.();
    }
  };
}
export const chores = createChoreHandler(getRuntime);
