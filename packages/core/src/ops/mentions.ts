import { and, eq, inArray, isNull, or } from "drizzle-orm";
import { z } from "zod";
import { inPerson } from "../acl/rights.ts";
import { handleTaken, mentionFallbacks } from "../agent-handles.ts";
import * as s from "../db/schema.ts";
import { agentAlias } from "../db/schema-ours.ts";
import { conflict, forbidden, found } from "../errors.ts";
import { type Patch, restore, rewrite } from "../mention-text.ts";
import { type Actor, defineOp, type RunContext } from "./define.ts";
import { actorRef, recordId } from "./fields.ts";
import { mentionPlaces, type Place, restriction } from "./mention-places.ts";

type Reversal = { key: string; patches: Record<string, Patch> };
const group = (p: Place) =>
  p.save ? (p.blockerKey ?? p.kind + p.id) : `options:${p.id}`;
const key = (p: Place) => p.draft ?? group(p);
const app = (ctx: RunContext) => {
  if (!inPerson(ctx) || (ctx.via !== "ui" && !ctx.app))
    forbidden("Sign in to Zack to replace mentions.");
};
const mine = (ctx: RunContext) =>
  or(
    eq(s.actor.id, ctx.actor.id),
    and(
      eq(s.actor.kind, "agent"),
      ctx.actor.role === "owner"
        ? undefined
        : eq(s.actor.ownerId, ctx.actor.id),
    ),
  );

/** A single history entry, including for an alias with no mentions. Keep
 * only edits and checksums in changes, never unpublished text. */
async function record(
  ctx: RunContext,
  actor: Actor,
  dropped: string[],
  edits: Reversal[],
  revertsId?: string,
) {
  const before = { handle: actor.handle, oldHandles: revertsId ? [] : dropped };
  const after = {
    handle: actor.handle,
    oldHandles: revertsId ? dropped : [],
    mentionsUndo: !!revertsId,
  };
  const op = revertsId ? "history.revert" : "actor.mentions";
  const audience = [ctx.actor.id];
  const [row] = await ctx.db
    .insert(s.event)
    .values({
      entity: "actor",
      entityId: actor.id,
      at: ctx.now.toISOString(),
      actorId: ctx.actor.id,
      via: ctx.via,
      op,
      audience,
      before,
      after,
      revertsId,
      summary: revertsId ? "Restored old mentions." : "Replaced old mentions.",
      changes: [
        {
          entity: "actor",
          id: actor.id,
          before: { ...before, edits },
          after,
          ...(ctx.app ? { app: true as const } : {}),
        },
      ],
    })
    .returning({ id: s.event.id });
  ctx.audit.eventIds.push(row.id);
  ctx.audit.events.push({
    entity: "actor",
    id: actor.id,
    actorId: ctx.actor.id,
    op,
  });
  return row.id;
}

async function clean(
  ctx: RunContext,
  actor: Actor,
  names: string[],
  places: Place[],
  free: Set<string>,
  apply: boolean,
) {
  const report = {
    id: actor.id,
    handle: actor.handle,
    handles: names,
    mentions: 0,
    places: 0,
    denied: 0,
    others: 0,
    typing: 0,
    tooLong: 0,
    uncertain: 0,
    replaced: 0,
  };
  const remaining = new Set<string>();
  const edits: Reversal[] = [];
  const handles = new Set(names);
  // An open shared draft and its publication have one edit lock. Keep
  // their common base aligned without counting it as a third text.
  const groups = new Map<string, Place[]>();
  for (const place of places) {
    const id = group(place);
    const rows = groups.get(id) ?? [];
    rows.push(place);
    groups.set(id, rows);
  }
  for (const rows of groups.values()) {
    const changes = rows.map((place) => {
      const { base, ...fields } = place.fields;
      const patch = rewrite(fields, handles, actor.handle, free);
      if (!place.save) {
        patch.uncertain.push(...patch.hits);
        patch.hits = [];
      }
      return { place, base, ...patch };
    });
    const hits = changes.flatMap((change) => change.hits);
    const uncertain = changes.flatMap((change) => change.uncertain);
    if (!hits.length && !uncertain.length) continue;
    let reason: "denied" | "others" | "typing" | "tooLong" | undefined;
    for (const { place, values } of changes) {
      const blocked = await restriction(ctx, place);
      if (blocked) {
        reason = blocked;
        break;
      }
      if (ctx.typingAt?.(place.kind, place.id)) reason = "typing";
      else if (place.fits && !place.fits(values)) reason = "tooLong";
    }
    const pending = reason || !apply;
    for (const { place, hits, uncertain } of changes)
      if (uncertain.length || (pending && hits.length))
        report.places += place.blockerKey && place.comment ? 2 : 1;
    report.mentions += uncertain.length + (pending ? hits.length : 0);
    report[reason === "denied" || reason === "others" ? reason : "uncertain"] +=
      uncertain.length;
    for (const name of uncertain) remaining.add(name);
    if (pending) {
      if (reason) report[reason] += hits.length;
      for (const name of hits) remaining.add(name);
      continue;
    }
    for (const { place, base, values, patches } of changes) {
      if (place.draft && changes.some((c) => !c.place.draft && c.hits.length)) {
        const common = rewrite({ base }, handles, actor.handle, free);
        Object.assign(values, common.values);
        Object.assign(patches, common.patches);
      }
      if (!place.save || !Object.keys(values).length) continue;
      await place.save(values);
      edits.push({ key: key(place), patches });
    }
    report.replaced += hits.length;
  }
  if (apply) {
    const dropped = names.filter((name) => !remaining.has(name));
    report.handles = names.filter((name) => remaining.has(name));
    if (dropped.length)
      await ctx.db
        .delete(agentAlias)
        .where(
          and(
            eq(agentAlias.agentId, actor.id),
            inArray(agentAlias.handle, dropped),
          ),
        );
    if (edits.length || dropped.length)
      await record(ctx, actor, dropped, edits);
  }
  return report;
}

async function scan(ctx: RunContext, replace?: { id: string; handle: string }) {
  app(ctx);
  const actors = await ctx.db
    .select()
    .from(s.actor)
    .where(
      and(
        mine(ctx),
        isNull(s.actor.removedAt),
        replace ? eq(s.actor.id, replace.id) : undefined,
      ),
    );
  if (replace) {
    if (!actors.length)
      forbidden("Choose your own profile or one of your agents.");
    if (actors[0].handle !== replace.handle)
      conflict("The handle has changed.");
  }
  const aliases = await ctx.db
    .select()
    .from(agentAlias)
    .where(
      inArray(
        agentAlias.agentId,
        actors.map((a) => a.id),
      ),
    )
    .orderBy(agentAlias.handle);
  if (!aliases.length) return [];
  const places = await mentionPlaces(
    ctx,
    aliases.map((a) => a.handle),
  );
  const dashed = places.flatMap((place) =>
    Array.from(
      JSON.stringify(place.fields).matchAll(
        /@([a-z0-9][a-z0-9-]*-)(?![\w-])/gi,
      ),
      (m) => m[1].toLowerCase(),
    ),
  );
  const free = await mentionFallbacks(ctx.db, dashed);
  const reports = [];
  for (const actor of actors) {
    const names = aliases
      .filter((a) => a.agentId === actor.id)
      .map((a) => a.handle);
    if (names.length)
      reports.push(await clean(ctx, actor, names, places, free, !!replace));
  }
  return reports;
}

export const mentionsPreview = defineOp({
  name: "actor.mentions_preview",
  kind: "read",
  mcp: "code-only",
  summary: "Count old mentions in the signed-in app.",
  input: z.strictObject({}),
  handler: (ctx) => scan(ctx),
});

export const mentions = defineOp({
  name: "actor.mentions",
  kind: "write",
  mcp: "code-only",
  summary: "Replace old mentions in the signed-in app.",
  input: z.strictObject({
    replace: z.strictObject({ id: recordId, handle: actorRef }),
  }),
  handler: (ctx, { replace }) => scan(ctx, replace),
});

export async function undoMentions(
  ctx: RunContext,
  event: typeof s.event.$inferSelect,
) {
  app(ctx);
  if (event.actorId !== ctx.actor.id)
    forbidden("Only the person who replaced these mentions can undo this.");
  const actor = found(
    await ctx.db.query.actor.findFirst({
      where: and(
        mine(ctx),
        eq(s.actor.id, event.entityId),
        isNull(s.actor.removedAt),
      ),
    }),
    "Actor",
  );
  if (
    event.after?.handle !== actor.handle ||
    (await ctx.db.query.event.findFirst({
      where: eq(s.event.revertsId, event.id),
    }))
  )
    conflict("The handle changed or this step was already undone.");
  const dropped = event.before?.oldHandles as string[];
  for (const name of dropped)
    if (await handleTaken(ctx.db, name))
      conflict("An old handle is already in use.");
  const edits = event.changes[0].before?.edits as Reversal[];
  // A partial pass kept some aliases. A later pass or an owner's
  // reassignment may have released them in the meantime.
  const retained = new Set<string>();
  for (const edit of edits)
    for (const { edits: lists } of Object.values(edit.patches))
      for (const list of lists)
        for (const { was } of list)
          if (!dropped.includes(was.toLowerCase()))
            retained.add(was.toLowerCase());
  if (retained.size) {
    const held = await ctx.db
      .select()
      .from(agentAlias)
      .where(
        and(
          eq(agentAlias.agentId, actor.id),
          inArray(agentAlias.handle, [...retained]),
        ),
      );
    if (held.length !== retained.size)
      conflict("Undo the newer handle change first.");
  }
  const places = new Map(
    (await mentionPlaces(ctx, [actor.handle])).map((p) => [key(p), p]),
  );
  for (const edit of edits) {
    const place = places.get(edit.key);
    if (
      !place?.save ||
      (await restriction(ctx, place)) ||
      ctx.typingAt?.(place.kind, place.id)
    )
      conflict("A text is unavailable or being edited.");
    await place.save(restore(place.fields, edit.patches, actor.handle));
  }
  if (dropped.length)
    await ctx.db.insert(agentAlias).values(
      dropped.map((handle) => ({
        handle,
        agentId: actor.id,
        ownerId: actor.ownerId,
      })),
    );
  return record(ctx, actor, dropped, [], event.id);
}
