import { createHash } from "node:crypto";
import { and, eq, inArray, isNull, lt, ne, or, sql } from "drizzle-orm";
import { isAreaOn } from "../areas.ts";
import { type Db, writeTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { Audit } from "../events.ts";
import { ensureAiActor } from "../ops/ai-actor.ts";
import type { OpContext, RunContext } from "../ops/define.ts";
import { enqueue, processingMeta, startJobs } from "../ops/sources.ts";
import { meetingSettings } from "./settings.ts";
import { meetingAudience } from "./visibility.ts";

export type MeetingDocument = {
  /** The platform's name for the document, so it is read once. */
  name: string;
  kind: "transcript" | "notes";
  text: string;
};
/** A meeting as a platform adapter (Google, Slack) reports it. */
export type MeetingArrival = {
  provider: (typeof s.meetingProvider.enumValues)[number];
  externalId: string;
  series?: { key: string; title: string };
  title: string;
  startedAt: string;
  endedAt?: string | null;
  participants: (s.MeetingParticipant & { slackUserId?: string })[];
  private?: boolean;
  /**
   * The platform could not say whether the meeting is private (a calendar or
   * space lookup failed). Nothing widens on such a look, and a meeting seen
   * only this way stays with its organizer.
   */
  unknownVisibility?: boolean;
  /** The organizer's email, who sees a meeting of unknown visibility. */
  organizer?: string;
  /**
   * Only the participants may see it whatever their number: a Slack DM or
   * private channel, or a participant lookup that failed for someone.
   */
  restricted?: boolean;
  /**
   * The connection generation (its connectedAt) the importer read with. An
   * arrival from a connection that was since disconnected or replaced is
   * dropped; manual paths leave it unset.
   */
  connection?: string;
  documents: MeetingDocument[];
  /** Documents the platform is still generating. */
  pending: number;
  meta?: Record<string, unknown>;
};
export type MeetingEnv = Pick<
  OpContext,
  "db" | "bus" | "extractor" | "push" | "background"
> & { now: Date };

type Meeting = typeof s.meeting.$inferSelect;

/** Writes a meeting and keeps its audience in step with state and people. */
export async function saveMeeting(
  ctx: RunContext,
  meeting: Meeting | undefined,
  fields: Partial<typeof s.meeting.$inferInsert>,
) {
  const merged = { ...(meeting ?? { meta: {}, participants: [] }), ...fields };
  const audience = await meetingAudience(ctx.db, {
    state: merged.state ?? "waiting",
    restricted: merged.restricted ?? false,
    participants: merged.participants ?? [],
    meta: merged.meta ?? {},
  });
  return meeting
    ? ctx.audit.update("meeting", meeting, { ...fields, audience })
    : ctx.audit.insert("meeting", {
        ...(fields as typeof s.meeting.$inferInsert),
        audience,
      });
}
/**
 * How long a meeting waits for a document the platform still announces as
 * being generated: 30 minutes without change once a transcript is there,
 * two hours when only notes are (the transcript usually follows). Either
 * order works: a document after processing re-runs the extraction and the
 * duplicate rule keeps every task once.
 */
export const settleMinutes = 30;
export const notesOnlyMinutes = 120;

/** Deep equality for stored values: dates as instants, objects in any key order. */
function same(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a === "string" && typeof b === "string") {
    const time = /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/;
    return (
      time.test(a) &&
      time.test(b) &&
      Date.parse(a.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00")) ===
        Date.parse(b.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00"))
    );
  }
  if (Array.isArray(a) && Array.isArray(b))
    return (
      a.length === b.length && a.every((item, index) => same(item, b[index]))
    );
  if (a && b && typeof a === "object" && typeof b === "object") {
    const left = Object.entries(a).filter(([, value]) => value !== undefined);
    const right = Object.entries(b).filter(([, value]) => value !== undefined);
    return (
      left.length === right.length &&
      left.every(([key, value]) =>
        same(value, (b as Record<string, unknown>)[key]),
      )
    );
  }
  return false;
}

/** Runs a write as the Zack KI agent, then publishes and starts its jobs. */
export async function systemWrite<T>(
  env: MeetingEnv,
  op: string,
  run: (ctx: RunContext) => Promise<T>,
) {
  const afterCommit: RunContext["afterCommit"] = [];
  let ctx: RunContext | undefined;
  const result = await writeTransaction(env.db, async (db) => {
    const at = env.now.toISOString();
    const bootstrap = new Audit(db, { actorId: null, via: "system", op, at });
    const actor = await ensureAiActor(db, bootstrap);
    const audit = new Audit(db, { actorId: actor.id, via: "system", op, at });
    ctx = { ...env, db, actor, via: "system", audit, afterCommit };
    const value = await run(ctx);
    await audit.flush(op);
    return { value, events: [...bootstrap.events, ...audit.events] };
  });
  env.bus?.publish(result.events);
  startJobs(afterCommit, { ...(ctx as RunContext), db: env.db });
  return result.value;
}

export async function resolveParticipants(
  db: Db,
  participants: MeetingArrival["participants"],
) {
  const emails = participants
    .map((person) => person.email?.toLowerCase())
    .filter((email): email is string => !!email);
  const slackIds = participants
    .map((person) => person.slackUserId)
    .filter((id): id is string => !!id);
  const actors =
    emails.length || slackIds.length
      ? await db
          .select({
            id: s.actor.id,
            email: sql<
              string | null
            >`lower(coalesce(${s.user.email}, ${s.actor.inviteEmail}))`,
            slackUserId: s.actor.slackUserId,
          })
          .from(s.actor)
          .leftJoin(s.user, eq(s.user.id, s.actor.userId))
          .where(
            and(
              eq(s.actor.kind, "human"),
              isNull(s.actor.disabledAt),
              or(
                emails.length
                  ? inArray(
                      sql`lower(coalesce(${s.user.email}, ${s.actor.inviteEmail}))`,
                      emails,
                    )
                  : undefined,
                slackIds.length
                  ? inArray(s.actor.slackUserId, slackIds)
                  : undefined,
              ),
            ),
          )
      : [];
  const seen = new Set<string>();
  return participants.flatMap(({ slackUserId, ...person }) => {
    const actor = actors.find(
      (candidate) =>
        (person.email && candidate.email === person.email.toLowerCase()) ||
        (slackUserId && candidate.slackUserId === slackUserId),
    );
    const key = actor?.id ?? `${person.email ?? ""}:${person.name}`;
    if (seen.has(key)) return [];
    seen.add(key);
    return [
      {
        name: person.name,
        ...(person.email ? { email: person.email.toLowerCase() } : {}),
        ...(actor ? { actorId: actor.id } : {}),
        ...(person.external && !actor ? { external: true } : {}),
      },
    ];
  });
}

function sourceText(meeting: Meeting, sections: string[]) {
  const date = new Intl.DateTimeFormat("de-DE", {
    dateStyle: "medium",
    timeStyle: "short",
    timeZone: process.env.ZACK_TZ ?? "Europe/Berlin",
  }).format(new Date(meeting.startedAt));
  const names = meeting.participants
    .map((person) => `${person.name}${person.external ? " (extern)" : ""}`)
    .join(", ");
  return [`# ${meeting.title} · ${date}`, `Teilnehmende: ${names}`, ...sections]
    .join("\n\n")
    .slice(0, 2_000_000);
}

function section(document: MeetingDocument & { revised?: boolean }) {
  return `## ${document.kind === "transcript" ? "Transkript" : "Notizen"}${document.revised ? " (überarbeitet)" : ""}\n${document.text.trim()}`;
}

/** Shorter texts ("Keine Notizen.") match too easily to merge two meetings. */
const minMatchLength = 200;
/** Identifies a document's text, so a revision is read and a copy is not. */
export const textHash = (text: string) =>
  createHash("sha256").update(text.trim()).digest("hex").slice(0, 32);

/**
 * The single entry point for every meeting platform. It records the meeting
 * once per platform ID, files new documents into the meeting's source and
 * applies the workspace rules. Extraction itself runs through the normal
 * source pipeline (`source.ingest`'s worker), never a second path.
 */
export async function receiveMeeting(env: MeetingEnv, arrival: MeetingArrival) {
  // The Meetings area is off: automatic intake pauses, nothing is stored.
  if (!(await isAreaOn(env.db, "meetings"))) return undefined;
  const participants = await resolveParticipants(env.db, arrival.participants);
  return systemWrite(env, "meeting.receive", (ctx) =>
    arriveIn(ctx, arrival, participants),
  );
}

/** receiveMeeting's write, also used by meeting.add inside its own transaction. */
export async function arriveIn(
  ctx: RunContext,
  arrival: MeetingArrival,
  participants: Awaited<ReturnType<typeof resolveParticipants>>,
) {
  if (arrival.connection !== undefined) {
    // Holds off a disconnect until this arrival is written, and drops an
    // arrival read before one.
    const [connection] = await ctx.db
      .select()
      .from(s.meetingConnection)
      .where(eq(s.meetingConnection.provider, arrival.provider))
      .for("share");
    if (
      !connection?.enabled ||
      String(connection.config.connectedAt ?? "") !== arrival.connection
    )
      return undefined;
  }
  const settings = await meetingSettings(ctx.db);
  const [existing] = await ctx.db
    .select()
    .from(s.meeting)
    .where(
      and(
        eq(s.meeting.provider, arrival.provider),
        eq(s.meeting.externalId, arrival.externalId),
      ),
    )
    .for("update");
  // A deleted meeting stays deleted: its tombstone blocks a re-import.
  if (existing?.meta.deletedAt) return existing;
  const hashes = new Map(
    arrival.documents
      .filter((document) => document.text.trim())
      .map((document) => [document.name, textHash(document.text)]),
  );
  // Across platforms only a long identical text counts as the same meeting.
  const matchable = new Set(
    arrival.documents
      .filter((document) => document.text.trim().length >= minMatchLength)
      .map((document) => hashes.get(document.name)),
  );
  // The same document reached through another door (a channel huddle's
  // canvas shared again in a DM) belongs to the meeting that read it: the
  // same platform name, or exactly the same text from any platform. Two
  // cards for one meeting are the smaller harm than one card for two, so
  // nothing looser than identical text merges across platforms.
  const names = arrival.documents.map((document) => document.name);
  // A pasted meeting is always its own: its author may not see the other.
  const others =
    arrival.provider !== "upload" && (names.length || matchable.size)
      ? await ctx.db
          .select()
          .from(s.meeting)
          .where(
            and(
              or(
                names.length
                  ? and(
                      eq(s.meeting.provider, arrival.provider),
                      sql`${s.meeting.documents} ?| array[${sql.join(
                        names.map((name) => sql`${name}`),
                        sql`, `,
                      )}]::text[]`,
                    )
                  : undefined,
                matchable.size
                  ? and(
                      ne(s.meeting.provider, arrival.provider),
                      sql`exists (select 1 from jsonb_each(${s.meeting.documents}) d where d.value->>'hash' in (${sql.join(
                        [...matchable].map((hash) => sql`${hash}`),
                        sql`, `,
                      )}))`,
                    )
                  : undefined,
              ),
              existing ? ne(s.meeting.id, existing.id) : undefined,
            ),
          )
      : [];
  const hashTaken = (other: Meeting, name: string) =>
    other.provider !== arrival.provider &&
    matchable.has(hashes.get(name)) &&
    Object.values(other.documents).some(
      (document) => document.hash && document.hash === hashes.get(name),
    );
  const taken = new Set(
    names.filter((name) =>
      others.some(
        (other) =>
          (other.provider === arrival.provider && other.documents[name]) ||
          hashTaken(other, name),
      ),
    ),
  );
  if (!existing && others[0] && names.every((name) => taken.has(name)))
    return others[0];

  let seriesId = existing?.seriesId ?? null;
  if (arrival.series && !seriesId) {
    const [series] = await ctx.db
      .select()
      .from(s.meetingSeries)
      .where(
        and(
          eq(s.meetingSeries.provider, arrival.provider),
          eq(s.meetingSeries.key, arrival.series.key),
        ),
      );
    seriesId = (
      series ??
      (await ctx.audit.insert("meeting_series", {
        provider: arrival.provider,
        key: arrival.series.key,
        title: arrival.series.title.slice(0, 200),
      }))
    ).id;
  }
  const people = participants.length
    ? participants
    : (existing?.participants ?? []);
  const internal = people.filter((person) => !person.external);
  const external = people.some((person) => person.external);
  // An incomplete look keeps what an earlier complete look found, and never
  // widens: a meeting first seen this way stays with its organizer.
  const unknown = !!arrival.unknownVisibility;
  const isPrivate = unknown ? (existing?.private ?? false) : !!arrival.private;
  const restricted =
    !!arrival.restricted ||
    isPrivate ||
    (people.length === 2 && internal.length === 2) ||
    (unknown && (existing?.restricted ?? true));
  const meta: Record<string, unknown> = { ...existing?.meta, ...arrival.meta };
  if (unknown && (!existing || existing.meta.visibility === "unknown")) {
    meta.visibility = "unknown";
    const [organizer] = arrival.organizer
      ? await ctx.db
          .select({ id: s.actor.id })
          .from(s.actor)
          .leftJoin(s.user, eq(s.user.id, s.actor.userId))
          .where(
            and(
              eq(s.actor.kind, "human"),
              isNull(s.actor.disabledAt),
              sql`lower(coalesce(${s.user.email}, ${s.actor.inviteEmail})) = ${arrival.organizer.toLowerCase()}`,
            ),
          )
      : [];
    if (organizer) meta.organizerId = organizer.id;
    else delete meta.organizerId;
  } else {
    delete meta.visibility;
    delete meta.organizerId;
  }
  const values = {
    title: arrival.title.slice(0, 200),
    startedAt: arrival.startedAt,
    endedAt: arrival.endedAt ?? existing?.endedAt ?? null,
    participants: people,
    external,
    private: isPrivate,
    restricted,
    pending: arrival.pending,
    seriesId,
    meta,
  };
  // A sync that only looks again changes nothing and writes no history.
  const unchanged =
    existing &&
    Object.entries(values).every(([key, value]) =>
      same(value, existing[key as keyof Meeting]),
    );
  let meeting = existing
    ? unchanged
      ? existing
      : await saveMeeting(ctx, existing, values)
    : await saveMeeting(ctx, undefined, {
        provider: arrival.provider,
        externalId: arrival.externalId,
        ...values,
      });
  const fresh = arrival.documents.flatMap((document) => {
    const hash = hashes.get(document.name);
    const known = meeting.documents[document.name];
    if (!hash || taken.has(document.name)) return [];
    if (!known) return [{ ...document, hash, revised: false }];
    // Read before hashes were kept: taken as read, never as a revision.
    if (!known.hash || known.hash === hash) return [];
    return [{ ...document, hash, revised: true }];
  });
  if (!fresh.length) {
    // Ended without any transcript or notes: nothing to read, ever.
    const ended = meeting.endedAt
      ? ctx.now.getTime() - Date.parse(meeting.endedAt)
      : 0;
    if (
      !meeting.sourceId &&
      meeting.pending === 0 &&
      meeting.state === "waiting" &&
      ended > 2 * settleMinutes * 60_000
    )
      meeting = await saveMeeting(ctx, meeting, { state: "empty" });
    return meeting;
  }

  const rule = meeting.private
    ? settings.privateRule
    : meeting.external
      ? settings.externalRule
      : "process";
  const documents = { ...meeting.documents };
  for (const document of fresh)
    documents[document.name] = {
      kind: document.kind,
      at: ctx.now.toISOString(),
      hash: document.hash,
    };
  if (rule === "skip" || meeting.state === "skipped") {
    // Nothing of a skipped meeting is kept but the fact that it happened.
    return saveMeeting(ctx, meeting, {
      documents,
      state: "skipped",
      arrivedAt: meeting.arrivedAt ?? ctx.now.toISOString(),
    });
  }
  const sections = [
    ...fresh.filter((document) => document.kind === "transcript"),
    ...fresh.filter((document) => document.kind === "notes"),
  ].map(section);
  let source = meeting.sourceId
    ? (
        await ctx.db
          .select()
          .from(s.source)
          .where(eq(s.source.id, meeting.sourceId))
      )[0]
    : undefined;
  if (source)
    source = await ctx.audit.update("source", source, {
      text: `${source.text}\n\n${sections.join("\n\n")}`.slice(0, 2_000_000),
    });
  else
    source = await ctx.audit.insert("source", {
      kind: "transcript",
      title: meeting.title,
      text: sourceText(meeting, sections),
      occurredAt: meeting.startedAt,
      projectId: meeting.projectId,
      status: "held",
      meta: { meetingId: meeting.id, meetingDate: meeting.startedAt },
      createdBy: ctx.actor.id,
    });
  const asking = rule === "ask" && !meeting.meta.approvedBy;
  meeting = await saveMeeting(ctx, meeting, {
    documents,
    sourceId: source.id,
    arrivedAt: ctx.now.toISOString(),
    state: asking
      ? "asking"
      : meeting.state === "ready" || meeting.state === "agent"
        ? meeting.state
        : "waiting",
  });
  if (asking) {
    await askFirst(ctx, meeting);
    return meeting;
  }
  // A late document re-runs the extraction over the whole meeting; the
  // finished meeting's tasks are matched, so nothing is created twice.
  if (
    meeting.state === "ready" ||
    meeting.state === "agent" ||
    (meeting.pending === 0 && meeting.endedAt)
  )
    return startMeeting(ctx, meeting, source);
  return meeting;
}

async function askFirst(ctx: RunContext, meeting: Meeting) {
  // The same people who may see the meeting while it waits.
  for (const actorId of meeting.audience ?? [])
    await ctx.audit.insert("inbox_item", {
      actorId,
      kind: "meeting",
      meetingId: meeting.id,
      title: meeting.title,
    });
}

/** Hands the meeting's source to the extraction worker. */
export async function startMeeting(
  ctx: RunContext,
  meeting: Meeting,
  source?: typeof s.source.$inferSelect,
) {
  if (!meeting.sourceId) return meeting;
  const [current] = source
    ? [source]
    : await ctx.db
        .select()
        .from(s.source)
        .where(eq(s.source.id, meeting.sourceId));
  if (!current) return meeting;
  const started = await ctx.audit.update("source", current, {
    status: "processing",
    error: null,
    projectId: meeting.projectId ?? current.projectId,
    meta: { ...current.meta, ...processingMeta(ctx) },
  });
  const processing = await ctx.audit.update("meeting", meeting, {
    state: "processing",
  });
  enqueue(ctx, started);
  return processing;
}

/**
 * Starts meetings whose documents have settled: all expected documents are
 * there, or the meeting ended long enough ago that a missing one is late.
 */
export async function settleMeetings(env: MeetingEnv) {
  const quiet = (minutes: number) =>
    new Date(env.now.getTime() - minutes * 60_000).toISOString();
  const hasTranscript = sql`exists (select 1 from jsonb_each(${s.meeting.documents}) d where d.value->>'kind' = 'transcript')`;
  const due = await env.db
    .select({ id: s.meeting.id })
    .from(s.meeting)
    .where(
      and(
        eq(s.meeting.state, "waiting"),
        sql`${s.meeting.sourceId} is not null`,
        or(
          and(eq(s.meeting.pending, 0), sql`${s.meeting.endedAt} is not null`),
          and(hasTranscript, lt(s.meeting.arrivedAt, quiet(settleMinutes))),
          lt(s.meeting.arrivedAt, quiet(notesOnlyMinutes)),
        ),
      ),
    );
  for (const { id } of due)
    await systemWrite(env, "meeting.settle", async (ctx) => {
      const [meeting] = await ctx.db
        .select()
        .from(s.meeting)
        .where(and(eq(s.meeting.id, id), eq(s.meeting.state, "waiting")))
        .for("update");
      if (meeting) await startMeeting(ctx, meeting);
    });
  return due.length;
}
