import { isAreaOn, mayEdit, readFor, schema } from "@zack/core";
import { getSessionCookie } from "better-auth/cookies";
import { and, eq, isNull } from "drizzle-orm";
import { z } from "zod";
import { editingKinds, typingMs } from "../editing/presence";
import { sessionIdentity } from "./auth.server";
import { EditingRoom } from "./editing-room";
import { configuredOrigin } from "./relay.server";
import { getRuntime } from "./runtime.server";

const rooms = new Map<string, EditingRoom>();
export const typingAt = (kind: string, id: string) =>
  rooms
    .get(kind + id)
    ?.peers("")
    .some((peer) => peer.typing > 0) ?? false;
/** After commit only. Never put a draft on the general event bus. */
export function draftChanged(input: unknown) {
  const { kind, id } = input as { kind: string; id?: string };
  if (id) rooms.get((kind === "page" ? "doc" : kind) + id)?.draftChanged();
}

const counts = new Map<string, number>();
const target = z.object({
  kind: z.enum(editingKinds),
  id: z.uuid(),
  tab: z.uuid(),
});
const update = z.object({
  sequence: z.int().positive(),
  cursor: z
    .object({
      anchor: z
        .object({
          index: z.int().nonnegative(),
          version: z.string().max(64),
        })
        .nullable(),
      typing: z.int().min(0).max(typingMs),
    })
    .nullable(),
});
const headers = { "cache-control": "no-store" };
const empty = (status: number) => new Response(null, { status, headers });

/** Session only. Keep even the existence of a cursor off the agent stream. */
export async function editing(request: Request): Promise<Response> {
  const post = request.method === "POST";
  if (
    request.headers.has("authorization") ||
    !getSessionCookie(request.headers)
  )
    return empty(401);
  const origin = request.headers.get("origin");
  if ((post || origin) && origin !== configuredOrigin()) return empty(403);
  const identify = async () => {
    const actor = (await sessionIdentity(request.headers, true, true))?.actor;
    return actor?.kind === "human" && !actor.disabledAt && !actor.removedAt
      ? actor.id
      : null;
  };
  const who = await identify();
  if (!who) return empty(401);
  const viewer = who;
  // A shared limit across the person's tabs, even with invented tab ids.
  const count = counts.get(viewer) ?? 0;
  if (count >= 20) return empty(429);
  if (!count) setTimeout(() => counts.delete(viewer), 1000).unref();
  counts.set(viewer, count + 1);

  const data = post
    ? await request.json().catch(() => null)
    : Object.fromEntries(new URL(request.url).searchParams);
  const address = target.safeParse(data);
  if (!address.success) return empty(404);
  const { kind, id, tab } = address.data;
  const key = viewer + tab;
  const subject = kind + id;
  const { db, bus } = await getRuntime();
  const table = schema[kind === "contact" ? "crmContact" : kind];
  const area = kind === "idea" ? "ideas" : kind === "asset" ? "asse" : null;
  const visible = () =>
    readFor(db, viewer, async (tx) => {
      if (area && !(await isAreaOn(tx, area))) return false;
      if (kind === "contact") {
        const [contact] = await tx
          .select({ id: schema.crmContact.id })
          .from(schema.crmContact)
          .innerJoin(
            schema.project,
            eq(schema.project.id, schema.crmContact.projectId),
          )
          .where(
            and(
              eq(schema.crmContact.id, id),
              isNull(schema.project.archivedAt),
            ),
          );
        return !!contact;
      }
      const [row] = await tx
        .select({ id: table.id })
        .from(table)
        .where(
          and(
            eq(table.id, id),
            kind === "asset" ? isNull(schema.asset.archivedAt) : undefined,
            kind === "routine" ? isNull(schema.routine.removedAt) : undefined,
          ),
        );
      return !!row;
    });
  // A reader may propose wiki text. Other texts require Edit.
  const allowed = (who: string) =>
    mayEdit(db, who, kind === "contact" ? "crm_contact" : kind, id);
  if (!(await visible())) return empty(404);
  if (kind !== "doc" && !(await allowed(viewer))) return empty(403);
  if (post && data.probe === true) return empty(204);
  if (post) {
    const result = update.safeParse(data);
    if (!result.success) return empty(400);
    rooms.get(subject)?.update(key, result.data.sequence, result.data.cursor);
    return empty(204);
  }

  const room = rooms.get(subject) ?? new EditingRoom();
  rooms.set(subject, room);
  const encoder = new TextEncoder();
  let cleanup = () => {};
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      let closed = false;
      let checking = false;
      let pending = false;
      let accessChanged = false;
      function close() {
        if (closed) return;
        cleanup();
        controller.close();
      }
      // Coalesce bursts. Recheck the session and row before every delivery,
      // including the initial snapshot after a reconnect.
      async function refresh() {
        if (closed) return;
        if (checking) {
          pending = true;
          return;
        }
        checking = true;
        try {
          do {
            pending = false;
            accessChanged = false;
            const peers = room.peers(viewer);
            const current = [];
            // A suggestion is private. Only editors share cursors, even
            // before the first keystroke has created a draft.
            if (await allowed(viewer)) {
              for (const peer of peers)
                if (await allowed(peer.id)) current.push(peer);
            } else if (kind !== "doc") return close();
            else room.leaveField(key);
            if ((await identify()) !== viewer || !(await visible()))
              return close();
            // Continuous typing must not starve delivery. Only a permission
            // change invalidates this snapshot before the next check.
            if (closed || accessChanged) continue;
            if ((controller.desiredSize ?? 0) < -10) return close();
            controller.enqueue(
              encoder.encode(`data: ${JSON.stringify(current)}\n\n`),
            );
          } while (pending && !closed);
        } catch {
          close();
        } finally {
          checking = false;
        }
      }
      const signal = async () => {
        try {
          if (
            (await identify()) === viewer &&
            (await allowed(viewer)) &&
            (await visible()) &&
            !closed
          )
            controller.enqueue(encoder.encode("event: draft\ndata: {}\n\n"));
        } catch {
          close();
        }
      };
      const leave = room.join(key, viewer, refresh, signal);
      const unsubscribe = bus.subscribe((event) => {
        if (event.entity === "access" || event.accessChanged)
          accessChanged = true;
        else if (event.entity !== kind || event.id !== id) return;
        void refresh();
      });
      const heartbeat = setInterval(refresh, 15_000);
      heartbeat.unref();
      cleanup = () => {
        closed = true;
        clearInterval(heartbeat);
        unsubscribe();
        leave();
        if (room.empty && rooms.get(subject) === room) rooms.delete(subject);
        request.signal.removeEventListener("abort", close);
      };
      if (request.signal.aborted) return close();
      request.signal.addEventListener("abort", close, { once: true });
      controller.enqueue(encoder.encode("retry: 1000\n\n"));
      void refresh();
    },
    cancel() {
      cleanup();
    },
  });
  return new Response(body, {
    headers: {
      ...headers,
      "content-type": "text/event-stream; charset=utf-8",
      "x-accel-buffering": "no",
    },
  });
}
