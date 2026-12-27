import { and, eq, inArray, sql } from "drizzle-orm";
import { AiUnavailable, problemText } from "../ai/problem.ts";
import { type Db, resultRows, writeTransaction } from "../db/index.ts";
import type * as s from "../db/schema.ts";
import { chore } from "../db/schema-ours.ts";
import { choose, present, selectAgent, sourceOwner } from "./access.ts";
import { logChore } from "./log.ts";
import type { Chore, Delegate } from "./types.ts";

type Source = typeof s.source.$inferSelect;
const attemptOf = (source: Source) =>
  and(
    sql`${chore.subject}->>'source'=${source.id}`,
    sql`${chore.subject}->>'attempt'=${String(source.meta?.processingAttempt)}`,
    inArray(chore.state, [
      "waiting",
      "leased",
      "answered",
      "failed",
      "obsolete",
    ]),
  );
export const closed = (
  state: "done" | "failed" | "obsolete",
  now: Date,
  reason: Chore["reason"] = null,
) => ({
  state,
  reason,
  finishedAt: now.toISOString(),
  request: null,
  answer: null,
  leaseId: null,
  leaseEnd: null,
});

/** Ends a chore and says so in the history. Personal work is told once for
 * all parts of its source (settlePersonal). */
export async function finish(
  db: Db,
  row: Chore,
  state: "done" | "failed",
  now: Date,
  reason: Chore["reason"] = null,
) {
  await db
    .update(chore)
    .set({
      ...closed(state, now, reason),
      agentId: row.agentId,
      // What was read stays, so trying again goes on from here.
      ...(state === "failed" &&
        row.subject.kind === "file" && { answer: row.answer }),
    })
    .where(eq(chore.id, row.id));
  if (row.subject.kind !== "personal")
    await logChore(db, row, state, now, reason);
}

export async function release(
  db: Db,
  row: Chore,
  now: Date,
  reason: Chore["reason"] = "timeout",
) {
  if (row.attempts >= 3 && row.subject.kind === "file")
    return finish(db, row, "failed", now, reason);
  await db
    .update(chore)
    .set(
      row.attempts >= 3 && row.subject.kind === "personal"
        ? closed(reason === "changed" ? "obsolete" : "failed", now, reason)
        : {
            state: "waiting",
            ...(row.subject.kind === "file" && { request: null }),
            attempts: row.attempts,
            leaseId: null,
            leaseEnd: null,
            retried: false,
          },
    )
    .where(eq(chore.id, row.id));
}

/** Only the background extractor waits. Its existing restart scan comes back
 * with the same source attempt and part numbers, even for long transcripts. */
export function personalDelegate(
  db: Db,
  source: Source,
  part: number,
): Delegate {
  return async (job, request) => {
    if (!source.meta?.processingAttempt) return null;
    let id = "";
    for (;;) {
      const result = await writeTransaction(db, async (tx) => {
        const now = new Date();
        const [prior] = await tx
          .select()
          .from(chore)
          .where(
            and(
              attemptOf(source),
              sql`(${chore.subject}->>'part')::int=${part}`,
            ),
          );
        let row = prior;
        if (!row) {
          const owner = await sourceOwner(tx, source.id);
          if (
            !owner?.person ||
            owner.attempt !== source.meta?.processingAttempt
          )
            return null;
          const [listener] = await tx
            .execute(sql`select 1 from ours_chore_agent c join actor a on a.id=c.agent_id
            where a.owner_id=${owner.person} and ${present(now)} limit 1`)
            .then(resultRows);
          if (!listener) return null;
          const [queued] = await tx
            .insert(chore)
            .values({
              job,
              request,
              projects: owner.project ? [owner.project] : [],
              subject: {
                kind: "personal",
                source: source.id,
                person: owner.person,
                attempt: owner.attempt,
                part,
              },
            })
            .returning();
          row = queued;
        }
        id = row.id;
        if (row.state === "failed" || row.state === "obsolete") return null;
        if (row.state === "leased" && Date.parse(row.leaseEnd ?? "") > +now)
          return "wait";
        if (row.state === "leased") {
          await release(tx, row, now);
          if (row.attempts >= 3) return null;
        }
        let reason: Chore["reason"] = "timeout";
        if (row.state === "answered") {
          if (
            !row.request ||
            JSON.parse(row.request.data).sourceText !==
              JSON.parse(request.data).sourceText
          )
            reason = "changed";
          else if (!row.agentId) reason = "access";
          else {
            const choice = await selectAgent(tx, row, now, {
              holder: row.agentId,
            });
            if (choice.id)
              return { value: row.answer, model: `agent:${choice.id}` };
            reason = choice.reason;
          }
        } else if (row.attempts < 3) {
          const choice = await selectAgent(tx, row, now);
          if (choice.id) return "wait";
          reason = choice.reason;
        }
        await tx
          .update(chore)
          .set(
            closed(reason === "changed" ? "obsolete" : "failed", now, reason),
          )
          .where(eq(chore.id, row.id));
        return null;
      });
      if (result !== "wait") return result;
      // An inexpensive unlocked read during inference. Recheck under the lock
      // on a transition, loss of presence, or lease expiry.
      for (let n = 0; n < 10; n++) {
        await new Promise((resolve) => setTimeout(resolve, 500));
        const [current] = await db
          .select({ state: chore.state, end: chore.leaseEnd })
          .from(chore)
          .where(eq(chore.id, id));
        if (
          current?.state !== "leased" ||
          Date.parse(current.end ?? "") <= Date.now()
        )
          break;
      }
    }
  };
}

/** Check every part again under the source writer's lock. A lost grant on an
 * earlier part invalidates the whole result. Never retain transcripts. */
export async function settlePersonal(db: Db, source: Source, using: boolean) {
  const rows = await db.select().from(chore).where(attemptOf(source));
  const now = new Date();
  let author: string | undefined;
  for (const row of rows) {
    if (row.state !== "answered" || !using) continue;
    if (!row.agentId || !(await choose(db, row, now, { holder: row.agentId })))
      throw new AiUnavailable("failed", problemText.failed);
    author = row.agentId;
  }
  for (const row of rows)
    if (row.state !== "failed" && row.state !== "obsolete")
      await db
        .update(chore)
        .set(
          using && row.state === "answered"
            ? closed("done", now)
            : closed("failed", now, "program"),
        )
        .where(eq(chore.id, row.id));
  // A part that failed was read by the server's model instead, if it has one.
  const ended = rows.filter((row) => row.state !== "obsolete");
  const failed = ended.find((row) => !using || row.state !== "answered");
  const told = failed ?? ended[0];
  if (told)
    await logChore(
      db,
      { ...told, attempts: Math.max(...ended.map((row) => row.attempts)) },
      failed ? "failed" : "done",
      now,
      failed && (failed.reason ?? "program"),
    );
  return author;
}
