import { randomUUID } from "node:crypto";
import { and, asc, desc, eq, or, type SQL, sql } from "drizzle-orm";
import { aiJobs } from "../ai/jobs.ts";
import { wrap } from "../ai/run.ts";
import { type Db, resultRows } from "../db/index.ts";
import { chore, choreAgent } from "../db/schema-ours.ts";
import type { Actor } from "../ops/define.ts";
import { active, choose, seen, selectAgent } from "./access.ts";
import { filingRequest, keepFacts, screenFacts } from "./filing.ts";
import { held, isHeld, pressing } from "./parts.ts";
import { closed, release } from "./personal.ts";
import type { Chore } from "./types.ts";
import { validate } from "./validate.ts";
import { finishWiki, wikiProblem } from "./wiki.ts";

const leaseSeconds = 300;
const done = { state: "done" } as const;
type Failure = {
  reason: "limit" | "signed_out" | "program" | "timeout" | "stopped";
  until?: string;
};

async function retry(
  db: Db,
  row: Chore,
  now: Date,
  reason: NonNullable<Chore["reason"]> = "timeout",
) {
  if (row.subject.kind === "wiki" && row.attempts >= 3)
    await finishWiki(db, row, now, null, undefined, reason);
  else await release(db, row, now, reason);
}

/** The choice just changed under the workspace lock. A remaining, wider
 * scope still covers its lease. Personal work never needs a workspace pick. */
export async function returnUnpicked(db: Db, now: Date, agentId?: string) {
  const rows = await db
    .select()
    .from(chore)
    .where(
      and(
        eq(chore.state, "leased"),
        sql`${chore.subject}->>'kind'='wiki' and ${chore.leaseEnd}>${now.toISOString()}`,
        agentId ? eq(chore.agentId, agentId) : undefined,
      ),
    );
  for (const row of rows)
    if (row.agentId && !(await choose(db, row, now, { holder: row.agentId })))
      await release(db, { ...row, attempts: row.attempts - 1 }, now);
}

/** A heartbeat only touches this listener's row. No domain lock while polling. */
export async function listen(
  db: Db,
  actor: Actor,
  connectionId: string | null,
) {
  if (
    !actor.ownerId ||
    !resultRows(
      await db.execute(
        sql`select a.id from actor a join actor p on p.id=a.owner_id where a.id=${actor.id} and ${active}`,
      ),
    ).length
  )
    return false;
  await seen(db, actor.id, connectionId, new Date());
  return true;
}

/** A hint only. Recheck the row, credential and rights under the write lock. */
export async function findChore(db: Db, actor: Actor) {
  const now = new Date();
  const rows = await db
    .select()
    .from(chore)
    .where(
      and(
        sql`(${chore.state}='waiting' or (${chore.state}='leased' and ${chore.leaseEnd}<=${now.toISOString()}))`,
        sql`(${chore.subject}->>'person'=${actor.ownerId} or
        (${chore.subject}->>'kind'='wiki' and exists
          (select 1 from ours_chore_pick where agent_id=${actor.id})))`,
        sql`not ${held(sql`${chore.id}`)}`,
      ),
    )
    .orderBy(
      // Between two parts a source is still being filed: nothing cuts in.
      desc(
        sql`${chore.subject}->>'kind'='file' and (${chore.subject}->>'part')::int>0`,
      ),
      desc(or(chore.urgent, pressing(sql`${chore.id}`)) as SQL),
      asc(chore.createdAt),
      asc(chore.id),
    );
  for (const row of rows)
    if (
      (row.request || row.subject.kind === "file") &&
      row.attempts < 3 &&
      (await choose(db, row, now, { free: true })) === actor.id
    )
      return row.id;
  return null;
}

/** The public id is a fresh lease id, even when the same agent gets a retry. */
export async function nextChore(
  db: Db,
  actor: Actor,
  candidate: string,
  now: Date,
) {
  const [row] = await db.select().from(chore).where(eq(chore.id, candidate));
  if (
    !row ||
    row.attempts >= 3 ||
    (row.state !== "waiting" &&
      !(row.state === "leased" && Date.parse(row.leaseEnd ?? "") <= +now)) ||
    (await isHeld(db, row)) ||
    (await choose(db, row, now, { free: true })) !== actor.id
  )
    return null;
  const problem =
    row.subject.kind === "wiki" && (await wikiProblem(db, row, now));
  if (problem) {
    await finishWiki(db, row, now, null, undefined, problem);
    return null;
  }
  const request =
    row.subject.kind === "file"
      ? await filingRequest(db, actor.id, row)
      : row.request;
  if (!request) return null;
  // Leases this agent let expire go back to the queue.
  const leases = await db
    .select()
    .from(chore)
    .where(and(eq(chore.agentId, actor.id), eq(chore.state, "leased")));
  for (const lease of leases)
    if (lease.id !== row.id && Date.parse(lease.leaseEnd ?? "") <= +now)
      await retry(db, lease, now);
  const [{ atOnce }] = await db
    .select({ atOnce: choreAgent.atOnce })
    .from(choreAgent)
    .where(eq(choreAgent.agentId, actor.id));
  const id = randomUUID();
  await db
    .update(chore)
    .set({
      state: "leased",
      agentId: actor.id,
      leaseId: id,
      leaseEnd: new Date(+now + leaseSeconds * 1000).toISOString(),
      attempts: row.attempts + 1,
      retried: false,
      request,
    })
    .where(eq(chore.id, row.id));
  const { system, data, schema } = request;
  return {
    id,
    tier: aiJobs[row.job].tier,
    system,
    prompt: wrap(JSON.parse(data)),
    schema,
    leaseSeconds,
    // How many chores the listener may run at the same time.
    atOnce,
  };
}

export async function answerChore(
  db: Db,
  actor: Actor,
  id: string,
  input: { text: string } | Failure,
  now: Date,
  firstRound = false,
) {
  const [row] = await db
    .select()
    .from(chore)
    .where(
      and(
        eq(chore.leaseId, id),
        eq(chore.agentId, actor.id),
        eq(chore.state, "leased"),
      ),
    );
  if (!row || Date.parse(row.leaseEnd ?? "") <= +now) return null;
  const stopped = "reason" in input && input.reason === "stopped";
  await db
    .update(choreAgent)
    .set({ seenAt: now.toISOString() })
    .where(eq(choreAgent.agentId, actor.id));
  if (stopped) {
    if (+now - Date.parse(row.createdAt) <= 86_400_000) row.attempts--;
    await retry(db, row, now);
    return done;
  }
  const problem =
    row.subject.kind === "wiki" && (await wikiProblem(db, row, now));
  if (problem) {
    await finishWiki(db, row, now, null, undefined, problem);
    return null;
  }
  const choice = await selectAgent(db, row, now, { holder: actor.id });
  if (choice.reason) {
    await retry(db, row, now, choice.reason);
    return null;
  }
  if ("reason" in input) {
    if (input.reason === "limit") {
      row.attempts--;
      await db
        .update(choreAgent)
        .set({
          pauseUntil:
            input.until && Date.parse(input.until) > +now
              ? input.until
              : new Date(+now + 3600_000).toISOString(),
        })
        .where(eq(choreAgent.agentId, actor.id));
    }
    await retry(
      db,
      row,
      now,
      input.reason === "timeout" ? "timeout" : "program",
    );
    return done;
  }
  if (!row.request) return null;
  let reply = validate(
    row.subject.kind === "wiki" ? row.subject.job : row.subject.kind,
    row.request,
    input.text,
  );
  // A restart may have lost the correction note after the write committed.
  // Older listeners omit the round and retain the original two-post protocol.
  const correctable = !row.retried || firstRound;
  if (typeof reply !== "string" && reply.kind === "file") {
    const { value, note } = screenFacts(actor, row.request, reply.value);
    // The second answer counts without the facts that still break a rule.
    reply = note && correctable ? note : { ...reply, value };
  }
  if (typeof reply === "string") {
    if (correctable) {
      if (!row.retried)
        await db
          .update(chore)
          .set({ retried: true })
          .where(eq(chore.id, row.id));
      return {
        state: "again",
        note: `${reply} Return one complete object matching the schema.`,
      } as const;
    }
    if (row.subject.kind !== "personal") await retry(db, row, now, "format");
    else
      await db
        .update(chore)
        .set(closed("failed", now, "format"))
        .where(eq(chore.id, row.id));
    return null;
  }
  if (reply.kind === "wiki") await finishWiki(db, row, now, reply.value, actor);
  else if (reply.kind === "file")
    await keepFacts(db, actor, row, reply.value, now);
  else
    await db
      .update(chore)
      .set({
        state: "answered",
        answer: reply.value,
        leaseId: null,
        leaseEnd: null,
      })
      .where(eq(chore.id, row.id));
  return done;
}
