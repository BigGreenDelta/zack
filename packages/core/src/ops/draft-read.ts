import { and, arrayContains, eq, inArray } from "drizzle-orm";
import { permits } from "../access.ts";
import { asServer } from "../acl/identity.ts";
import { mayEdit } from "../acl/recipients.ts";
import { actor } from "../db/schema.ts";
import { textDraft as d } from "../db/schema-ours.ts";
import { forbidden } from "../errors.ts";
import type { OpContext } from "./define.ts";

type Kind = "doc" | "task";
type Notice = { draftNotice?: string };
type Reader = Pick<OpContext, "actor" | "db">;

/** Only ids already returned under this reader's rights. Even a View agent
 * gets the line. Never lift the role to read either text or a revision. */
export async function draftNotices(ctx: Reader, kind: Kind, visible: string[]) {
  const result = new Map<string, Notice>();
  if (ctx.actor.kind !== "agent" || !visible.length) return result;
  const key = kind === "doc" ? d.docId : d.taskId;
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
        draftNotice: `${first ? "Draft only" : "Newer draft"} by ${who ? `@${who}` : "a former member"} since ${new Date(since).toISOString()}. Only if your person asks via draft.ask and you have Edit, repeat ${kind}.get with draftHelp=true (CLI --draft-help).`,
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
  const denied =
    "Draft help requires a request from your person and Edit on this record.";
  if (
    ctx.actor.kind !== "agent" ||
    !ctx.actor.ownerId ||
    ctx.tokenLimit ||
    ctx.readonly ||
    !permits(ctx.scopes, { kind: "write" }) ||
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
      ),
    );
  if (!row) forbidden(denied);
  return { draftText: row.text };
}
