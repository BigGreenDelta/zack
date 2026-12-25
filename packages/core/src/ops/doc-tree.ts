import { inArray, sql } from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import { type Db, resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { conflict, forbidden } from "../errors.ts";
import type { RunContext } from "./define.ts";

/**
 * A subpage has the project of its parent, so a page that changes its project
 * takes everything below it along: at every depth, archived pages and drafts
 * too. One statement does it, whatever the size. The rules of the database
 * hold for each row, as for a page that is moved alone.
 */
const below = (roots: string[]) => sql`tree as (
  select id, project_id as target, true as root from doc where id in ${roots}
  union select c.id, t.target, false from doc c join tree t on c.parent_id = t.id
)`;

/** Gives all pages below these the project of the page they are below. */
export async function bringSubpages(ctx: RunContext, roots: string[]) {
  if (!roots.length) return 0;
  if (ctx.actor.kind === "agent") {
    // The same rule as for the page itself (memoryWriteRoute).
    const [others] = resultRows<{ some: boolean }>(
      await ctx.db.execute(sql`with recursive ${below(roots)}
        select exists (select 1 from tree join doc d on d.id = tree.id
          where not root and d.project_id is distinct from target
            and not (d.draft and d.created_by = ${ctx.actor.id} and d.archived_at is null)) as some`),
    );
    if (others?.some)
      forbidden(
        "Only a human can move a page to another project when published or archived pages, or drafts of others, are below it.",
        "Ask your human to move it. Its subpages go along.",
      );
  }
  const pages = resultRows<{
    id: string;
    was: string | null;
    now: string | null;
  }>(
    await ctx.db.execute(sql`with recursive ${below(roots)}, along as (
        select distinct on (d.id) d.id, d.project_id as was, tree.target as now
        from tree join doc d on d.id = tree.id where not root and d.project_id is distinct from target
      ) update doc set project_id = along.now from along where doc.id = along.id
      returning doc.id, along.was, along.now`),
  );
  ctx.audit.cameAlong(pages);
  return pages.length;
}

/** In the history a page that came along has nothing but its project. */
const cameAlong = ({ entity, before, after }: s.Change) =>
  entity === "doc" &&
  !!before &&
  !!after &&
  [before, after].every(
    (row) => Object.keys(row).sort().join() === "id,projectId",
  );

/** Takes the pages that came along out of an entry that is to be undone. */
export function splitSubpages(event: typeof s.event.$inferSelect) {
  const along = event.changes.filter(cameAlong);
  return {
    event: along.length
      ? { ...event, changes: event.changes.filter((row) => !cameAlong(row)) }
      : event,
    along,
  };
}

/**
 * The undo of a move, once the page itself is back: what is below it now goes
 * with it, also a page made there since. A page that has left the tree since
 * then stops the undo, unless it is back in its old project or deleted.
 */
export async function undoSubpages(
  ctx: RunContext,
  changes: s.Change[],
  along: s.Change[],
) {
  const roots = changes
    .filter(
      ({ entity, before, after }) =>
        entity === "doc" &&
        before &&
        after &&
        before.projectId !== after.projectId,
    )
    .map(({ id }) => id);
  await bringSubpages(ctx, roots);
  for (const { id, before, after } of changes)
    if (roots.includes(id)) await tellFormerReaders(ctx, after, before);
  if (!along.length) return;
  const old = new Map(along.map(({ id, before }) => [id, before?.projectId]));
  const pages = await ctx.db
    .select({ id: s.doc.id, projectId: s.doc.projectId })
    .from(s.doc)
    .where(inArray(s.doc.id, [...old.keys()]));
  if (pages.some(({ id, projectId }) => projectId !== old.get(id)))
    conflict(
      "This record changed after the event. Revert newer changes first.",
    );
}

/**
 * What a move would do, for the question a screen asks before it: how many
 * pages change their project, and whether other people can read them then.
 */
export async function previewMove(
  ctx: RunContext,
  doc: Pick<typeof s.doc.$inferSelect, "id" | "projectId">,
  projectId: string | null,
) {
  if (doc.projectId === projectId)
    return { pages: 1, readersChange: false, forEveryone: false };
  const [row] = resultRows<{ pages: number }>(
    await ctx.db.execute(
      sql`with recursive ${below([doc.id])} select count(distinct id)::int as pages from tree`,
    ),
  );
  return {
    pages: row?.pages ?? 1,
    ...(await readers(ctx.db, doc.projectId, projectId)),
  };
}

/** People, their levels, and whether one of them reads a project; null is no project: everyone. */
const people = sql`a as (
          select id from actor where kind = 'human' and disabled_at is null and removed_at is null
        ), l as (
          select a.id as who, x.* from a cross join lateral acl.levels(a.id) x
        )`;
const sees = (project: string | null) =>
  project
    ? sql`exists (select 1 from l where l.who = a.id and l.project_id = ${project}::uuid and l.level > 0)`
    : sql`true`;

/**
 * Nobody hears of a page they may not see, so those who could read it before
 * this move would keep its title on the screen. They are told to look again:
 * no name, no id, not who moved it.
 */
export async function tellFormerReaders(
  ctx: RunContext,
  from: s.Snapshot | null,
  to: s.Snapshot | null,
) {
  const [was, now] = [from, to].map(
    (row) => (row?.projectId ?? null) as string | null,
  );
  if (was === now || !now || process.env.ZACK_ACL === "off") return;
  const lost = resultRows<{ id: string }>(
    await asServer(ctx.db, () =>
      ctx.db.execute(
        sql`with ${people} select a.id from a where ${sees(was)} and not ${sees(now)}`,
      ),
    ),
  );
  if (lost.length)
    ctx.audit.events.push({
      entity: "doc",
      id: "",
      op: "doc.changed",
      actorId: null,
      audience: lost.map(({ id }) => id),
    });
}

/** Compares who can read two projects. */
async function readers(db: Db, from: string | null, to: string | null) {
  if (process.env.ZACK_ACL === "off")
    return { readersChange: false, forEveryone: true };
  const [row] = resultRows<{ change: boolean; open: boolean }>(
    await asServer(db, () =>
      db.execute(sql`with ${people} select exists (select 1 from a where ${sees(from)} <> ${sees(to)}) as change,
          not exists (select acl.in_project(${to}::uuid)) as open`),
    ),
  );
  return {
    readersChange: row?.change === true,
    forEveryone: row?.open === true,
  };
}
