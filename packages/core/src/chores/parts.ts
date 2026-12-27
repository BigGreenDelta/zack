import { type SQL, sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import { active, chosen } from "./access.ts";
import type { Chore } from "./types.ts";

// A long chat is stored in several parts, each a source with a filing chore of
// its own, tied by `meta.session` and numbered by `meta.part`. The parts of one
// chat are filed one after the other, so a later one sees the pages of the
// earlier ones. Whether a part has to wait is worked out from the chores and
// sources each time: a part that ended, is deleted or never came holds nobody.

/** Every open part of every chat, read once for all chores: a listener that
 * waits asks every second. Two saves with one number count as they came. */
const parts = sql`with part as materialized (select h.id, h.state, h.urgent, h.subject->>'person' person,
    x.project_id, x.meta->>'session' session,
    row(x.meta->'part', x.created_at, x.id) place
  from ours_chore h join source x on x.id = (h.subject->>'source')::uuid
  where h.subject->>'kind' = 'file' and h.state in ('waiting', 'leased', 'answered')
    and jsonb_typeof(x.meta->'session') = 'string' and x.meta->>'session' <> ''
    and jsonb_typeof(x.meta->'part') = 'number')`;

/** One that none of the person's agents may read would hold the rest forever. */
const possible = () =>
  process.env.ZACK_ACL === "off"
    ? sql`true`
    : sql`(e.state <> 'waiting' or exists (
  select 1 from actor a join actor p on p.id = a.owner_id
    join ours_chore_agent c on c.agent_id = a.id
  where ${active} and ${chosen} and p.id::text = e.person
    and case when e.project_id is null then not acl.own_set(a.id)
      else acl.may(a.id, 'project', e.project_id::text, 2) end))`;

/** The parts of the same chat before this one, or after it in the other order.
 * Not a join of the parts with themselves: that grows with the square. */
const chat = (order: SQL) =>
  sql`over (partition by e.person, e.session order by e.place ${order}
    rows between unbounded preceding and 1 preceding)`;

/** Whether an earlier part of the same chat is still to be filed. */
export const held = (id: SQL) =>
  sql`${id} in (${parts} select id from (
    select e.id, bool_or(${possible()}) ${chat(sql`asc`)} held from part e) l where held)`;

/** An urgent part makes the ones it waits for urgent too. */
export const pressing = (id: SQL) =>
  sql`${id} in (${parts} select id from (
    select e.id, bool_or(e.urgent) ${chat(sql`desc`)} pressing from part e) l where pressing)`;

export async function isHeld(db: Db, { id }: Pick<Chore, "id">) {
  const rows = await db.execute(sql`select 1 where ${held(sql`${id}::uuid`)}`);
  return resultRows(rows).length > 0;
}

/** The sources that hold the other parts of this chore's chat. */
export async function otherParts(db: Db, { id }: Pick<Chore, "id">) {
  const rows = resultRows<{ id: string }>(
    await db.execute(sql`select x.id from ours_chore c
      join source y on y.id = (c.subject->>'source')::uuid
      join source x on x.meta->'session' = y.meta->'session' and x.id <> y.id
      join ours_chore e on e.subject->>'source' = x.id::text
      where c.id = ${id} and jsonb_typeof(y.meta->'session') = 'string'
        and y.meta->>'session' <> '' and e.subject->>'kind' = 'file'
        and e.subject->>'person' = c.subject->>'person'`),
  );
  return rows.map((row) => row.id);
}
