import { randomUUID } from "node:crypto";
import { and, asc, eq, inArray, sql } from "drizzle-orm";
import { hasEvidence, normalizeEvidence } from "../ai/batches.ts";
import { extractionResultSchema } from "../ai/index.ts";
import { aiJobs } from "../ai/jobs.ts";
import { type MemoryJobInput, output } from "../ai/memory.ts";
import type { assemblePrompt } from "../ai/prompt.ts";
import { wrap } from "../ai/run.ts";
import { type Db, resultRows } from "../db/index.ts";
import { chore, choreAgent } from "../db/schema-ours.ts";
import type { Actor } from "../ops/define.ts";
import { active, choose, seen } from "./access.ts";
import { closed, release } from "./personal.ts";
import type { Chore } from "./types.ts";
import { currentWiki, finishWiki } from "./wiki.ts";

const leaseSeconds = 300;
const retryNote =
  "The last answer failed validation. Return one complete object matching the schema. Use only supplied references and literal quotes.";
const idle = { idle: true, again: 600 } as const;
const done = { state: "done" } as const;
type Failure = {
  reason: "limit" | "signed_out" | "program" | "timeout";
  until?: string;
};

async function retry(db: Db, row: Chore, now: Date) {
  if (row.subject.kind === "wiki" && row.attempts >= 3)
    await finishWiki(db, row, now, null);
  else await release(db, row, now);
}

/** All three operations run in a short writeTransaction after reauthentication.
 * The public id is a fresh lease id, even when the same agent gets a retry. */
export async function nextChore(
  db: Db,
  actor: Actor,
  connectionId: string | null,
  now: Date,
  heartbeat = true,
) {
  if (
    !actor.ownerId ||
    !resultRows(
      await db.execute(
        sql`select a.id from actor a join actor p on p.id=a.owner_id where a.id=${actor.id} and ${active}`,
      ),
    ).length
  )
    return idle;
  if (heartbeat) await seen(db, actor.id, connectionId, now);
  const rows = await db
    .select()
    .from(chore)
    .where(inArray(chore.state, ["waiting", "leased"]))
    .orderBy(asc(chore.createdAt), asc(chore.id));
  const busy = rows.some(
    (r) =>
      r.agentId === actor.id &&
      r.state === "leased" &&
      Date.parse(r.leaseEnd ?? "") > +now,
  );
  if (busy) return null;
  // Clear every expired lease before assigning an older waiting row.
  for (const row of rows)
    if (row.state === "leased" && Date.parse(row.leaseEnd ?? "") <= +now)
      await retry(db, row, now);
  for (const row of rows) {
    if (row.state === "leased" && Date.parse(row.leaseEnd ?? "") > +now)
      continue;
    if (!row.request || row.attempts >= 3) continue;
    if ((await choose(db, row, now, { free: true })) !== actor.id) continue;
    if (row.subject.kind === "wiki" && !(await currentWiki(db, row, now))) {
      await finishWiki(db, row, now, null);
      continue;
    }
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
      })
      .where(eq(chore.id, row.id));
    const { system, data, schema } = row.request;
    return {
      id,
      tier: aiJobs[row.job].tier,
      system,
      prompt: wrap(JSON.parse(data)),
      schema,
      leaseSeconds,
    };
  }
  return null;
}

function validate(row: Chore, text: string) {
  if (!row.request) return null;
  try {
    const raw = JSON.parse(text);
    if (JSON.stringify(raw).includes("\\u0000")) return null;
    const data = JSON.parse(row.request.data);
    if (row.subject.kind === "wiki") {
      const value = output[row.subject.job].parse(raw);
      if (
        "standMd" in value &&
        value.standMd &&
        Array.from(value.standMd).length > data.standMaxChars
      )
        return null;
      if (
        "standSources" in value &&
        !output.stand_refresh
          .parse(value)
          .standSources.every((id) =>
            (data as MemoryJobInput["stand_refresh"]).entries.some(
              (e) => e.id === id,
            ),
          )
      )
        return null;
      if ("ref" in value) {
        const source = (data as MemoryJobInput["fact_check"]).sources.find(
          (s) => s.ref === value.ref,
        );
        if (value.ref !== null && !source) return null;
        if (value.quote !== null && !source?.content.includes(value.quote))
          return null;
        if (
          value.verdict === "corrected" &&
          (!value.quote ||
            !value.passage ||
            !data.standMd?.includes(value.passage))
        )
          return null;
      }
      return { kind: "wiki" as const, value };
    }
    const input: ReturnType<typeof assemblePrompt>["data"] = data;
    const value = extractionResultSchema.parse(raw);
    const parts = [
      ...value.tasks,
      ...value.timeline,
      ...(value.ideas ?? []),
      ...(value.wins ?? []),
      ...(value.projectStatuses ?? []),
      ...(value.meeting?.decisions ?? []),
    ];
    const source = normalizeEvidence(input.sourceText);
    if (parts.some((p) => !hasEvidence(source, p.evidence))) return null;
    const destinations = [
      ...value.tasks,
      ...value.timeline,
      ...(value.wins ?? []),
      ...(value.projectStatuses ?? []),
      value.meeting,
    ];
    if (
      destinations.some(
        (p) =>
          p?.project &&
          !input.projects.some((project) => project.slug === p.project),
      )
    )
      return null;
    return { kind: "personal" as const, value };
  } catch {
    return null;
  }
}

export async function answerChore(
  db: Db,
  actor: Actor,
  id: string,
  input: { text: string } | Failure,
  now: Date,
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
  await db
    .update(choreAgent)
    .set({ seenAt: now.toISOString() })
    .where(eq(choreAgent.agentId, actor.id));
  if (!(await choose(db, row, now, { holder: actor.id }))) {
    await retry(db, row, now);
    return null;
  }
  if (row.subject.kind === "wiki" && !(await currentWiki(db, row, now))) {
    await finishWiki(db, row, now, null);
    return null;
  }
  if ("reason" in input) {
    if (input.reason === "limit")
      await db
        .update(choreAgent)
        .set({
          pauseUntil: input.until ?? new Date(+now + 3600_000).toISOString(),
        })
        .where(eq(choreAgent.agentId, actor.id));
    await retry(db, row, now);
    return done;
  }
  const reply = validate(row, input.text);
  if (!reply) {
    if (!row.retried) {
      await db.update(chore).set({ retried: true }).where(eq(chore.id, row.id));
      return { state: "again", note: retryNote } as const;
    }
    if (row.subject.kind === "wiki") await finishWiki(db, row, now, null);
    else
      await db
        .update(chore)
        .set(closed("failed", now))
        .where(eq(chore.id, row.id));
    return null;
  }
  if (reply.kind === "wiki") await finishWiki(db, row, now, reply.value, actor);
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
