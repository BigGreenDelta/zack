import { sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import { resultRows } from "../db/index.ts";
import type { RunContext } from "../ops/define.ts";
import { active, online } from "./access.ts";
import { retryable } from "./retry.ts";
import type { Chore } from "./types.ts";

export async function candidates(ctx: RunContext) {
  return resultRows<{
    id: string;
    agent: string;
    name: string;
    person: string;
    personId: string;
    enabled: boolean;
    seenAt: string | null;
    online: boolean;
    pauseUntil: string | null;
    atOnce: number;
    writable: boolean;
    readOnlyConnections: string[];
  }>(
    await ctx.db.execute(sql`
    select a.id,a.handle agent,a.name,p.handle person,p.id "personId",
      coalesce(c.enabled,false) enabled,c.seen_at "seenAt",c.pause_until "pauseUntil",coalesce(c.at_once,1) "atOnce",
      coalesce(${online(ctx.now)},false) online,
      array(select k.id::text from agent_connection k where k.agent_id=a.id and k.owner_id=p.id
        and k.revoked_at is null and k.issued_at is not null and k.scopes=array['zack:read']::text[]
        and (k.expires_at is null or k.expires_at>${ctx.now.toISOString()})
        order by k.last_used_at desc nulls last,k.id) "readOnlyConnections",
      (exists(select 1 from api_token t where t.actor_id=a.id and t.revoked_at is null
        and not exists(select 1 from ours_token_limit l where l.token_id=t.id))
       or exists(select 1 from agent_connection k where k.agent_id=a.id and k.owner_id=p.id
        and k.revoked_at is null and k.issued_at is not null
        and (k.expires_at is null or k.expires_at>${ctx.now.toISOString()})
        and k.scopes && array['zack:work','zack:admin'])) writable
    from actor a join actor p on p.id=a.owner_id left join ours_chore_agent c on c.agent_id=a.id
    where ${active} and (${ctx.actor.role === "owner"} or p.id=${ctx.actor.id}) order by a.handle`),
  );
}

type Candidate = Awaited<ReturnType<typeof candidates>>[number];

/** Only the human workspace owner sees these totals. Never return a page
 * identifier, address, or title, including when making a request. */
export async function coverage(
  db: Db,
  who: Candidate,
  projectId: string | null,
) {
  const acl = process.env.ZACK_ACL !== "off";
  const [summary] = resultRows<{ total: number; hidden: number }>(
    await db.execute(sql`
    with pages as (select id from doc where archived_at is null and not draft and faded_at is null
      ${projectId ? sql`and project_id in (with recursive branch(id) as (select ${projectId}::uuid union select p.id from project p join branch b on p.parent_id=b.id) select * from branch)` : sql``})
    select count(*)::int total,${acl ? sql`cardinality(acl.out_of_sight(${who.id},'doc',array(select id::text from pages)))` : sql`0`} hidden from pages`),
  );
  const missing = acl
    ? resultRows<{ id: string; project: string; person: boolean }>(
        await db.execute(sql`
    select p.id,p.slug project,m.level>0 person from project p
    join acl.levels(${who.id}) a on a.project_id=p.id
    join acl.levels(${who.personId}) m on m.project_id=p.id
    where a.level=0 and p.archived_at is null
    ${projectId ? sql`and p.id in (select project_id from acl.chain() where at=${projectId})` : sql``}
    order by p.slug`),
      )
    : [];
  return { ...summary, missing };
}

export async function dashboard(ctx: RunContext) {
  const { db } = ctx;
  const owner = ctx.actor.role === "owner";
  const agents = await candidates(ctx);
  const requests = resultRows<{
    id: string;
    agent: string;
    project: string | null;
    kind: string;
    state: string;
    cardId: string;
    connection: string | null;
  }>(
    await db.execute(sql`
    select distinct on (r.agent_id,r.kind,r.project_id,i.meta->>'connection') r.id,a.handle agent,p.slug project,r.kind,r.state,r.card_id "cardId",i.meta->>'connection' connection
    from ours_chore_access r join actor a on a.id=r.agent_id left join project p on p.id=r.project_id
    left join inbox_item i on i.id=r.card_id
    where ${owner} or (r.person_id=${ctx.actor.id} and r.state='requested'
      and (r.project_id is null or ${process.env.ZACK_ACL === "off" ? sql`true` : sql`acl.may(${ctx.actor.id},'project',r.project_id::text,1)`}))
    order by r.agent_id,r.kind,r.project_id,i.meta->>'connection',r.created_at desc,r.id desc`),
  );
  const rows = owner
    ? resultRows<{
        agent: string;
        project: string | null;
        id: string | null;
        position: number;
      }>(
        await db.execute(sql`
    select a.handle agent,p.slug project,p.id,o.position from ours_chore_pick o
    join actor a on a.id=o.agent_id left join project p on p.id=o.project_id order by o.position`),
      )
    : [];
  const picks = [];
  for (const { id, ...pick } of rows) {
    const who = agents.find((a) => a.agent === pick.agent);
    const { hidden, total, missing } = who
      ? await coverage(db, who, id)
      : { hidden: 0, total: 0, missing: [] };
    const warnings = [];
    if (!who) warnings.push({ reason: "removed", fix: "owner" });
    else {
      if (!who.enabled)
        warnings.push({ reason: "switch_off", fix: who.person });
      if (!who.writable)
        warnings.push({ reason: "read_only", fix: who.person });
      if (missing.some((p) => !p.person))
        warnings.push({ reason: "person_access", fix: "groups" });
      if (missing.some((p) => p.person))
        warnings.push({ reason: "agent_projects", fix: who.person });
      if (hidden)
        warnings.push({
          reason: "hidden_pages",
          fix: missing.some((p) => !p.person) ? "groups" : who.person,
        });
    }
    picks.push({
      ...pick,
      enabled: who?.enabled ?? false,
      seenAt: who?.seenAt ?? null,
      online: who?.online ?? false,
      pauseUntil: who?.pauseUntil ?? null,
      hidden,
      total,
      warnings,
      requestable: missing.filter((p) => p.person).map((p) => p.project),
      requests: requests.filter(
        (r) =>
          r.agent === pick.agent &&
          (r.project === null || missing.some((p) => p.project === r.project)),
      ),
    });
  }
  // No personal subjects in another member's report, even for an owner.
  const work = resultRows<{
    job: string;
    state: string;
    reason: Chore["reason"];
    attempts: number;
    retried: boolean;
    retryId: string | null;
    agent: string | null;
    urgent: boolean;
    source: { id: string; title: string } | null;
    createdAt: string;
    finishedAt: string | null;
  }>(
    await db.execute(sql`
    select c.job,c.state,c.reason,c.attempts,(c.retried or c.retry_of is not null or c.attempts>1) retried,
      case when (${owner} and ${retryable}) or (c.state='failed' and c.subject->>'kind'='file') then c.id end "retryId",
      a.handle agent,c.urgent,
      case when f.id is not null then json_build_object('id',f.id,'title',f.title) end source,
      c.created_at "createdAt",c.finished_at "finishedAt"
      from ours_chore c left join actor a on a.id=c.agent_id
      left join source f on c.subject->>'kind'='file' and f.id::text=c.subject->>'source'
      where ((${owner} and c.subject->>'kind'='wiki') or c.subject->>'person'=${ctx.actor.id})
      and (c.finished_at is null or c.finished_at>=date_trunc('week',${ctx.now.toISOString()}::timestamptz,${ctx.tz ?? process.env.ZACK_TZ ?? "Europe/Berlin"}))
      order by c.created_at desc`),
  );
  return { agents, picks, requests, work };
}
