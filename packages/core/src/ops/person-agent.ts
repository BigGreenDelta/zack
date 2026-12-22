import { and, asc, desc, eq, gte, isNotNull, sql } from "drizzle-orm";
import { levelScope } from "../access.ts";
import type { AreaState } from "../area-definitions.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { liveMeeting } from "../meetings/visibility.ts";
import type { OpContext } from "./define.ts";
import { activeActor } from "./recipients.ts";
import { personOf } from "./records.ts";

/** An agent that has not come back for this long no longer does anybody's work. */
export const quietAgentDays = 30;

/**
 * When this agent last used a credential that still lets it write (a token,
 * or a connection above read only); a new one counts from its first day. Null
 * without one: an agent that was only created, or is built into the server.
 */
const lastWorked = (now: Date) => sql<string | null>`greatest(
  (select max(coalesce(${s.apiToken.lastUsedAt}, ${s.apiToken.createdAt}))
    from ${s.apiToken}
    where ${s.apiToken.actorId} = ${s.actor.id} and ${s.apiToken.revokedAt} is null),
  (select max(coalesce(${s.agentConnection.lastUsedAt}, ${s.agentConnection.issuedAt}))
    from ${s.agentConnection}
    where ${s.agentConnection.agentId} = ${s.actor.id}
      and ${s.agentConnection.issuedAt} is not null
      and ${s.agentConnection.revokedAt} is null
      and (${s.agentConnection.expiresAt} is null or ${s.agentConnection.expiresAt} > ${now.toISOString()})
      and ${s.agentConnection.scopes} && array[${levelScope.work}, ${levelScope.admin}]::text[])
)`;

/**
 * The agent that picks up what is left undone for a person: one that still
 * comes by (`quietAgentDays`), the most recent first, `preferred` before all.
 * Work given to an agent nobody starts any more would be lost silently.
 */
export async function workingAgent(
  db: Db,
  personId: string,
  now: Date,
  preferred?: string,
) {
  const cutoff = new Date(+now - quietAgentDays * 86_400_000).toISOString();
  const [agent] = await db
    .select({ id: s.actor.id, handle: s.actor.handle })
    .from(s.actor)
    .where(
      and(
        eq(s.actor.kind, "agent"),
        eq(s.actor.ownerId, personId),
        activeActor(),
        sql`${lastWorked(now)} >= ${cutoff}::timestamptz`,
      ),
    )
    .orderBy(
      ...(preferred ? [desc(eq(s.actor.id, preferred))] : []),
      desc(lastWorked(now)),
      asc(s.actor.id),
    )
    .limit(1);
  return agent;
}

/**
 * Who does work that would otherwise lie on the Pinboard: the agent of the
 * person `actorId` stands for, else that person, else (they left) the first
 * workspace owner. `person` is always whose work it is.
 */
export async function whoPicksUp(db: Db, actorId: string, now: Date) {
  const [from] = await db.select().from(s.actor).where(eq(s.actor.id, actorId));
  const personId = from ? personOf(from) : null;
  const [person] = await db
    .select()
    .from(s.actor)
    .where(
      and(
        eq(s.actor.kind, "human"),
        activeActor(),
        personId
          ? sql`(${s.actor.id} = ${personId} or ${s.actor.role} = 'owner')`
          : eq(s.actor.role, "owner"),
      ),
    )
    .orderBy(
      ...(personId ? [desc(eq(s.actor.id, personId))] : []),
      asc(s.actor.createdAt),
      asc(s.actor.id),
    )
    .limit(1);
  if (!person) return undefined;
  const agent = await workingAgent(db, person.id, now, actorId);
  return { person, agent, handle: agent?.handle ?? person.handle };
}

/** Older leftovers are history: nobody wants last month read now. */
const leftoverDays = 14;

/**
 * What this agent has to pick up without anybody asking (its manual lists
 * it): its person's meetings no model could read, and the notes it stored to
 * file itself (`source.ingest` with extract "agent") before its session
 * ended. Notes count as filed once an import or a fact names the source;
 * without the wiki, once the agent put something on a timeline after them.
 */
export async function leftUndone(
  ctx: Pick<OpContext, "db" | "actor" | "now">,
  areas: AreaState,
) {
  const since = new Date(+ctx.now - leftoverDays * 86_400_000).toISOString();
  const cited = sql`exists (select 1 from ${s.docEntry}
    where ${s.docEntry.createdAt} >= ${s.source.createdAt}
      and strpos(concat_ws(' ', ${s.docEntry.source}, ${s.docEntry.sourceRef}), ${s.source.id}::text) > 0)`;
  const filed = areas.wiki
    ? cited
    : sql`(${cited} or exists (select 1 from ${s.timelineEntry}
        where ${s.timelineEntry.actorId} = ${ctx.actor.id}
          and ${s.timelineEntry.createdAt} >= ${s.source.createdAt}))`;
  const [meetings, notes] = await Promise.all([
    areas.meetings && ctx.actor.ownerId
      ? ctx.db
          .select({ id: s.meeting.id, title: s.meeting.title })
          .from(s.meeting)
          .where(
            and(
              eq(s.meeting.state, "agent"),
              eq(s.meeting.ownerId, ctx.actor.ownerId),
              liveMeeting,
              isNotNull(s.meeting.sourceId),
              gte(s.meeting.arrivedAt, since),
            ),
          )
          .orderBy(desc(s.meeting.startedAt))
      : [],
    ctx.db
      .select({ id: s.source.id, title: s.source.title })
      .from(s.source)
      .where(
        and(
          eq(s.source.createdBy, ctx.actor.id),
          sql`${s.source.meta}->>'awaitingIntake' = 'true'`,
          gte(s.source.createdAt, since),
          sql`not ${filed}`,
        ),
      )
      .orderBy(desc(s.source.createdAt)),
  ]);
  return { meetings, notes };
}
