import { and, eq, inArray, isNull, sql } from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import { isAreaOn } from "../areas.ts";
import { type Db, resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { sourceVisible } from "../meetings/visibility.ts";
import type { OpContext } from "../ops/define.ts";
import { workspaceUrl } from "../ops/fields.ts";
import { memoryVisibility } from "../ops/memory-visibility.ts";
import { held } from "./parts.ts";

// The section "Saved" of the wiki shows stored sources, not copies of them. How
// far the filing of one has come is worked out from its chore each time.

export type Saved = {
  state: "waiting" | "sorting" | "sorted" | "failed";
  urgent: boolean;
  note: string | null;
  finishedAt: string | null;
  /** Waits until an earlier part of the same chat is filed. */
  held: boolean;
};

/** The lasting address of a source: whoever may see the source can open it. */
export const sourceUrl = (ctx: Pick<OpContext, "origin">, id: string) =>
  workspaceUrl(ctx, `/wiki/saved/${id}`);

/**
 * The saved chats among these sources, or all of them, in the order of the
 * section: what still waits with urgent ones on top, what could not finish,
 * then what is sorted. Chores are closed to limited callers, so this reads
 * with the server's rights: show only sources the caller may see.
 */
export async function savedChats(
  db: Db,
  ids?: string[],
): Promise<Map<string, Saved>> {
  if (ids && !ids.length) return new Map();
  const rows = await asServer(db, async () =>
    resultRows<Saved & { id: string }>(
      await db.execute(sql`
      select id, state, urgent, note, "finishedAt", held from (
        select s.id, s.created_at, s.meta->>'note' note, c.finished_at "finishedAt",
          case when c.state = 'waiting' then ${held(sql`c.id`)} else false end held,
          coalesce(c.urgent, s.meta @> '{"urgent":true}', false) urgent,
          case
            when c.id is null and s.meta @> '{"awaitingIntake":true}' then 'waiting'
            when c.id is null or c.state = 'done' then 'sorted'
            when c.state in ('failed', 'obsolete') then 'failed'
            when c.state = 'waiting' and c.subject->>'part' = '0' then 'waiting'
            else 'sorting'
          end state
        from ${s.source} s
        left join ours_chore c on c.subject->>'kind' = 'file' and c.subject->>'source' = s.id::text
        where (c.id is not null or s.meta @> '{"origin":"fast-save"}')
          ${ids ? sql`and s.id = any(${`{${ids.join(",")}}`}::uuid[])` : sql``}
      ) saved
      order by case state when 'sorted' then 2 when 'failed' then 1 else 0 end,
        case when state <> 'sorted' then urgent end desc nulls last,
        case when state <> 'sorted' then created_at end,
        coalesce("finishedAt", created_at) desc, id`),
    ),
  );
  return new Map(rows.map(({ id, ...saved }) => [id, saved]));
}

/** The pages facts from this source went to, as far as the caller sees them. */
export async function pagesFrom(
  ctx: Pick<OpContext, "db" | "actor">,
  id: string,
): Promise<{ slug: string; title: string; draft: boolean }[]> {
  if (!(await isAreaOn(ctx.db, "wiki"))) return [];
  return ctx.db
    .selectDistinct({
      slug: s.doc.slug,
      title: s.doc.title,
      draft: s.doc.draft,
    })
    .from(s.docEntry)
    .innerJoin(s.doc, eq(s.doc.id, s.docEntry.docId))
    .where(
      and(
        memoryVisibility(ctx.actor).canSeeDoc(),
        isNull(s.doc.archivedAt),
        inArray(s.docEntry.reviewState, ["accepted", "pending"]),
        sql`strpos(concat_ws(' ', ${s.docEntry.source}, ${s.docEntry.sourceRef}), ${id}) > 0`,
      ),
    )
    .orderBy(s.doc.title);
}

/** The source a search names by its id, written alone or as `source:<id>`. */
export async function sourceById(
  ctx: Pick<OpContext, "db" | "actor">,
  query: string,
) {
  const id =
    /^(?:source:)?([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$/i.exec(
      query,
    )?.[1];
  if (!id) return [];
  return ctx.db
    .select({
      id: s.source.id,
      title: s.source.title,
      at: s.source.occurredAt,
    })
    .from(s.source)
    .where(
      and(
        eq(s.source.id, id),
        sourceVisible(ctx.actor.ownerId ?? ctx.actor.id),
      ),
    );
}
