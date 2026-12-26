import { and, eq, inArray, sql } from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import {
  type MemoryJob,
  type MemoryJobInput,
  type MemoryJobOutput,
  runMemoryJob,
  wikiRequest,
} from "../ai/memory.ts";
import { noticeOwners } from "../ai/notice.ts";
import { aiProvider } from "../ai/provider.ts";
import { inUpkeepSlot } from "../ai/upkeep-slots.ts";
import { isAreaOn } from "../areas.ts";
import { type Db, writeTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { chore } from "../db/schema-ours.ts";
import type { Actor, RunContext } from "../ops/define.ts";
import { factSources, finishModelWork } from "../ops/memory.ts";
import { choose, wikiProjects } from "./access.ts";
import { closed, release } from "./personal.ts";
import type { Chore, Subject } from "./types.ts";

type WikiInput = MemoryJobInput[MemoryJob];
type Page = Pick<typeof s.doc.$inferSelect, "id" | "updatedAt">;
type Work = { job: MemoryJob; input: WikiInput; doc: Page; duplicate?: Page };

/** Persist during the pass. Neither a listener nor a provider runs under its lock. */
export async function scheduleWiki(ctx: RunContext, work: Work, day: string) {
  return asServer(ctx.db, async () => {
    const { db } = ctx;
    const subject: Subject = {
      kind: "wiki",
      day,
      job: work.job,
      pages: [work.doc, ...(work.duplicate ? [work.duplicate] : [])].map(
        ({ id, updatedAt }) => ({ id, updatedAt }),
      ),
    };
    const { job, request } = wikiRequest(work.job, work.input);
    const projects = await wikiProjects(db, subject, request.data);
    if (!projects) return false;
    const [existing] = await db
      .select({ id: chore.id })
      .from(chore)
      .where(
        and(
          eq(chore.job, job),
          inArray(chore.state, ["waiting", "leased", "provider"]),
          sql`${chore.subject}->'pages'=${JSON.stringify(subject.pages)}::jsonb`,
        ),
      );
    if (existing) return false;
    const [row] = await db
      .insert(chore)
      .values({ job, subject, request, projects })
      .returning();
    ctx.afterCommit.push((db) => runWiki(db, row.id));
    return true;
  });
}

async function context(db: Db, now: Date, author?: Actor) {
  const actor =
    author ??
    (
      await db.select().from(s.actor).where(eq(s.actor.kind, "human")).limit(1)
    )[0];
  return { db, actor, now, via: "system" as const };
}

/** Recompute the citations with the page owner's present rights before sending
 * to either destination. A changed record makes the original request stale. */
export async function currentWiki(db: Db, row: Chore, now: Date) {
  if (
    row.subject.kind !== "wiki" ||
    !row.request ||
    !(await isAreaOn(db, "wiki"))
  )
    return false;
  const projects = await wikiProjects(db, row.subject, row.request.data);
  if (!projects || projects.join() !== row.projects.join()) return false;
  const input: WikiInput = JSON.parse(row.request.data);
  if ("sources" in input) {
    const [doc] = await db
      .select()
      .from(s.doc)
      .where(eq(s.doc.id, row.subject.pages[0].id));
    if (
      JSON.stringify(await factSources(await context(db, now), doc)) !==
      JSON.stringify(input.sources)
    )
      return false;
  }
  return true;
}

export async function finishWiki(
  db: Db,
  row: Chore,
  now: Date,
  value: MemoryJobOutput[MemoryJob] | null,
  author?: Actor,
) {
  if (row.subject.kind !== "wiki" || !row.request) return;
  const { job, day, pages } = row.subject;
  const input: WikiInput = JSON.parse(row.request.data);
  const outcome = await finishModelWork(
    db,
    await context(db, now, author),
    day,
    { job, input, doc: pages[0], duplicate: pages[1] },
    value,
    undefined,
    author,
  );
  await db
    .update(chore)
    .set({
      ...closed(outcome === "failed" || !value ? "failed" : "done", now),
      agentId: author?.id ?? null,
    })
    .where(eq(chore.id, row.id));
}

/** Run after commit and on the server's existing minute recovery tick. */
export async function runWiki(db: Db, id: string) {
  const reserved = await writeTransaction(db, async (tx) => {
    const now = new Date();
    const [row] = await tx.select().from(chore).where(eq(chore.id, id));
    if (!row?.request || row.subject.kind !== "wiki") return;
    if (row.state !== "waiting" && Date.parse(row.leaseEnd ?? "") > +now)
      return;
    if (row.attempts >= 3 || !(await currentWiki(tx, row, now)))
      return finishWiki(tx, row, now, null);
    if (row.state !== "waiting") await release(tx, row, now);
    if (await choose(tx, row, now)) return;
    if (!aiProvider()) {
      if (row.subject.notified) return;
      // Dismissing the notice covers the whole backlog, including new arrivals.
      const [waiting] = await tx
        .select({ id: chore.id })
        .from(chore)
        .where(
          and(
            eq(chore.state, "waiting"),
            sql`${chore.subject}->>'notified'='true'`,
          ),
        )
        .limit(1);
      await tx
        .update(chore)
        .set({ subject: { ...row.subject, notified: true } })
        .where(eq(chore.id, row.id));
      if (!waiting) await noticeOwners(tx, { kind: "chores_waiting" }, now);
      return;
    }
    const leaseEnd = new Date(+now + 600_000).toISOString();
    const [claim] = await tx
      .update(chore)
      .set({
        state: "provider",
        agentId: null,
        leaseEnd,
        attempts: row.attempts + 1,
        leaseId: sql`gen_random_uuid()`,
      })
      .where(eq(chore.id, id))
      .returning();
    return claim;
  });
  if (!reserved?.request || reserved.subject.kind !== "wiki") return;
  const { job } = reserved.subject;
  const input: WikiInput = JSON.parse(reserved.request.data);
  const result = await inUpkeepSlot(() => runMemoryJob(db, job, input)).catch(
    () => null,
  );
  await writeTransaction(db, async (tx) => {
    const [row] = await tx.select().from(chore).where(eq(chore.id, id));
    if (row?.state !== "provider" || row.leaseId !== reserved.leaseId) return;
    const now = new Date();
    await finishWiki(
      tx,
      row,
      now,
      (await currentWiki(tx, row, now)) ? result : null,
    );
  });
}

export async function resumeWiki(db: Db) {
  // A meeting can be removed or a source retried while the server is down.
  await writeTransaction(db, (tx) =>
    tx
      .update(chore)
      .set(closed("failed", new Date()))
      .where(
        and(
          inArray(chore.state, ["waiting", "leased", "answered"]),
          sql`${chore.subject}->>'kind'='personal' and not exists (
      select 1 from source x where x.id::text=${chore.subject}->>'source'
      and x.status='processing' and x.meta->>'processingAttempt'=${chore.subject}->>'attempt')`,
        ),
      ),
  );
  const rows = await db
    .select({ id: chore.id })
    .from(chore)
    .where(
      and(
        sql`${chore.subject}->>'kind'='wiki'`,
        inArray(chore.state, ["waiting", "leased", "provider"]),
      ),
    );
  await Promise.all(rows.map((row) => runWiki(db, row.id)));
}
