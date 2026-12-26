import { and, arrayContains, eq, inArray, sql } from "drizzle-orm";
import { permits } from "../access.ts";
import { asServer } from "../acl/identity.ts";
import { mayEdit } from "../acl/recipients.ts";
import { inPerson } from "../acl/rights.ts";
import { actor } from "../db/schema.ts";
import { textDraft as d } from "../db/schema-ours.ts";
import { forbidden } from "../errors.ts";
import type { OpContext } from "./define.ts";
import type { NoteKind } from "./note-drafts.ts";

type Kind = "doc" | "task";
type Notice = { draftNotice?: string };
type Reader = Pick<OpContext, "actor" | "db">;

/**
 * Whether a request that came in this way may read drafts at all: a person in
 * the signed-in app, or an agent that may write. The one test for the text of
 * a draft and for a file that is only in one (files.ts). Edit on the record and
 * an agent's invitation come on top.
 */
export const mayReadDrafts = (ctx: OpContext) =>
  ctx.actor.kind === "agent"
    ? !!ctx.actor.ownerId &&
      !ctx.tokenLimit &&
      !ctx.readonly &&
      permits(ctx.scopes, { kind: "write" })
    : inPerson(ctx) && (ctx.via === "ui" || !!ctx.app);

const instructions = (kind: Kind) =>
  `Ask your person to open the ${kind === "doc" ? "page" : "task"}, choose Draft actions > Help me with this draft and pick you. You need Edit.`;

/** Only ids already returned under this reader's rights. Even a View agent
 * gets the line. Never lift the role to read either text or a revision. */
export async function draftNotices(
  ctx: Reader,
  kind: Kind | NoteKind,
  visible: string[],
) {
  const result = new Map<string, Notice>();
  if (ctx.actor.kind !== "agent" || !visible.length) return result;
  const key = d[`${kind}Id`];
  const rows = await asServer(ctx.db, async () =>
    ctx.db
      .select({
        id: key,
        who: actor.handle,
        since: d.since,
        first: d.firstPublication,
      })
      .from(d)
      .leftJoin(actor, eq(d.changedBy, actor.id))
      .where(inArray(key, visible)),
  );
  for (const { id, who, since, first } of rows)
    if (id)
      result.set(id, {
        draftNotice: `${first ? "Draft only" : "Newer draft"} by ${who ? `@${who}` : "a former member"} since ${new Date(since).toISOString()}. ${first ? "No text has been published yet." : "This is the published text."}${kind === "task" || kind === "doc" ? ` Only if your person asks for help with the draft, repeat ${kind}.get with draftHelp=true (CLI --draft-help). If refused, ask your person to open the ${kind === "doc" ? "page" : "task"} and choose Draft actions > Help me with this draft.` : ""}`,
      });
  return result;
}

export async function draftHelp(
  ctx: OpContext,
  kind: Kind,
  id: string,
  requested?: boolean,
): Promise<{ draftText?: string }> {
  if (!requested) return {};
  const denied = `This draft is not open to you. ${instructions(kind)}`;
  if (
    ctx.actor.kind !== "agent" ||
    !mayReadDrafts(ctx) ||
    !ctx.actor.ownerId ||
    !(await mayEdit(ctx.db, ctx.actor.ownerId, kind, id)) ||
    !(await mayEdit(ctx.db, ctx.actor.id, kind, id))
  )
    forbidden(denied);
  const [row] = await ctx.db
    .select({ text: d.text })
    .from(d)
    .where(
      and(
        eq(kind === "doc" ? d.docId : d.taskId, id),
        arrayContains(d.helpFor, [ctx.actor.id]),
        sql`(${d.helpUntil} ->> ${ctx.actor.id}::text)::timestamptz > statement_timestamp()`,
      ),
    );
  if (!row) forbidden(denied);
  return { draftText: row.text };
}

/** One batch per list. Even where row policies can be skipped, a marker is
 * only for editors in the app. Agent notices carry no invitation or text. */
export async function noteMarks(
  ctx: OpContext,
  kind: NoteKind,
  ids: string[],
): Promise<Map<string, Notice & { sharedDraft?: boolean }>> {
  const marks = new Map<string, Notice & { sharedDraft?: boolean }>();
  if (!ids.length) return marks;
  if (ctx.actor.kind === "agent") return draftNotices(ctx, kind, ids);
  if (!mayReadDrafts(ctx)) return marks;
  const key = d[`${kind}Id`];
  const subject = kind === "contact" ? "crm_contact" : kind;
  const rows = await ctx.db
    .select({ id: key })
    .from(d)
    .where(
      and(
        inArray(key, ids),
        process.env.ZACK_ACL === "off"
          ? undefined
          : sql`acl.may(${ctx.actor.id}::uuid,${subject},${key}::text,2)`,
      ),
    );
  for (const { id } of rows) if (id) marks.set(id, { sharedDraft: true });
  return marks;
}

/** Call after the parallel record reads finish. Looking up an agent notice
 * temporarily restores the server role on the transaction. */
export async function markedNotes<T extends { id: string }>(
  ctx: OpContext,
  kind: NoteKind,
  rows: T[],
) {
  const marks = await noteMarks(
    ctx,
    kind,
    rows.map((row) => row.id),
  );
  return rows.map((row) => ({ ...row, ...marks.get(row.id) }));
}
