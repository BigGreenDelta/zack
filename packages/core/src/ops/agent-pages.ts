import { eq } from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import { mayEdit } from "../acl/recipients.ts";
import * as s from "../db/schema.ts";
import type { OpContext, RunContext } from "./define.ts";
import { stamp } from "./fields.ts";
import { hasMore, pageAgain, revertFacts } from "./import-undo.ts";
import { recordAppliedChange, syncDocLinks } from "./memory-core.ts";

/**
 * New wiki pages by a person's own agents: published at once when the person
 * chose that (`agent.autonomy`, the Agents page), else a draft for them. The
 * choice is part of the person's profile, beside their other agent settings.
 */

type Doc = typeof s.doc.$inferSelect;
type Event = typeof s.event.$inferSelect;
type Profile = OpContext["actor"]["capabilityProfile"];

export const newPageModes = ["draft", "publish"] as const;
export type NewPages = (typeof newPageModes)[number];

export const newPagesOf = (profile: Profile | undefined): NewPages =>
  profile?.newPages ?? "draft";

/** The person's profile with this choice; the default leaves no trace. */
export function withNewPages(profile: Profile, mode: NewPages) {
  const next: NonNullable<Profile> = {
    description: "",
    tags: [],
    allowed: [],
    ...profile,
  };
  if (mode === "publish") next.newPages = mode;
  else delete next.newPages;
  return next;
}

/**
 * Whether this agent's new page needs no person first. Never a playbook, never
 * while the person approves everything, and in a project only where the person
 * may write themselves.
 */
export async function publishesNewPage(
  ctx: OpContext,
  page: Pick<typeof s.doc.$inferInsert, "kind" | "playbook" | "projectId">,
) {
  const ownerId = ctx.actor.ownerId;
  if (ctx.actor.kind !== "agent" || !ownerId) return false;
  if (page.kind === "playbook" || page.playbook) return false;
  const [person] = await ctx.db
    .select({
      autonomy: s.actor.autonomyPreset,
      profile: s.actor.capabilityProfile,
    })
    .from(s.actor)
    .where(eq(s.actor.id, ownerId));
  if (newPagesOf(person?.profile) !== "publish") return false;
  if (person.autonomy === "approval") return false;
  return !page.projectId || mayEdit(ctx.db, ownerId, "project", page.projectId);
}

/**
 * Tells the page's person about a page their agent published, with the one
 * step that takes it back. Call it once the page is complete: the record's
 * event holds everything written so far. Nothing to tell about a draft.
 */
export async function recordNewPage(
  ctx: RunContext,
  page: Doc,
  source: string,
  quote?: string,
) {
  if (ctx.actor.kind !== "agent" || page.draft) return;
  await recordAppliedChange(ctx, null, page, source, {
    quote,
    summary: `@${ctx.actor.handle} published the new page ${page.slug}.`,
  });
}

/** The page an event published at once for an agent, if it did that. */
export const publishedPage = (event: Pick<Event, "changes">) =>
  event.changes.find(
    ({ entity, before, after }) =>
      entity === "doc" && !before && after?.draft === false,
  )?.id;

/**
 * The page undoing this event takes back: the event published it for an agent,
 * or brought it back after somebody took it back. Any other undo that brought a
 * page back, of an archive or a merge, is undone like every other change.
 */
export async function pageToTakeBack(
  { db }: RunContext,
  event: Event,
  author: string | null,
) {
  if (author === "agent") return publishedPage(event);
  const page = pageAgain(event);
  if (!page) return undefined;
  // Undos form a chain. What its first entry did says what they are about.
  return asServer(db, async () => {
    for (let { revertsId } = event; revertsId; ) {
      const [undone] = await db
        .select({ event: s.event, author: s.actor.kind })
        .from(s.event)
        .leftJoin(s.actor, eq(s.event.actorId, s.actor.id))
        .where(eq(s.event.id, revertsId));
      if (undone?.author === "agent" && publishedPage(undone.event) === page)
        return page;
      revertsId = undone?.event.revertsId ?? null;
    }
  });
}

/**
 * Takes a page back that an agent published: it goes to the archive whole, with
 * its facts and whatever was written since, so restoring it loses nothing. A
 * page an import made stays if anything else is on it: only its facts go.
 */
export async function takeBackPage(ctx: RunContext, id: string, event: Event) {
  const [page] = await ctx.db.select().from(s.doc).where(eq(s.doc.id, id));
  const summary = `Took back ${page?.slug ?? event.after?.slug ?? "a page"}.`;
  const { importId } = page ?? {};
  let primary = { entity: "doc" as "doc" | "doc_entry", id };
  if (page && !page.archivedAt)
    if (importId && (await hasMore(ctx, page, importId))) {
      const [fact] = await revertFacts(ctx, importId, id);
      if (fact) primary = { entity: "doc_entry", id: fact.id };
      await syncDocLinks(ctx, id);
    } else await ctx.audit.update("doc", page, { archivedAt: stamp(ctx) });
  const undone =
    (await ctx.audit.flush(summary, event.id, primary)) ??
    // Someone archived it before: the record is settled all the same.
    (await ctx.audit.flushKept(summary, event));
  return { id: undone.id, revertsId: event.id };
}
