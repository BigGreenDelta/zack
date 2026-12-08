import { and, eq, inArray, isNull, ne, notInArray, sql } from "drizzle-orm";
import {
  extractBatches,
  hasEvidence,
  normalizeEvidence,
} from "../ai/batches.ts";
import {
  aiUnavailable,
  recordUsage,
  type UsageRecord,
  workspaceSettings,
} from "../ai/budget.ts";
import { createExtractor, type ExtractionResult } from "../ai/index.ts";
import { type Db, writeTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { OpError } from "../errors.ts";
import { Audit } from "../events.ts";
import type { OpContext, RunContext } from "../ops/define.ts";
import { checkText, daysAfter, today } from "../ops/fields.ts";
import { catalog, startJobs, zackAi } from "../ops/sources.ts";
import { createTask } from "../ops/tasks.ts";
import { configuredPush, sendPush } from "../push.ts";
import { devExtractor } from "./rehearsal.ts";

type Source = typeof s.source.$inferSelect;
type Meeting = typeof s.meeting.$inferSelect;
const openStates = ["draft", "backlog", "todo", "doing", "review"] as const;
const maxTasks = 10;

const tz = () => process.env.ZACK_TZ ?? "Europe/Berlin";
export const shortDate = (at: string) =>
  new Intl.DateTimeFormat("de-DE", {
    day: "numeric",
    month: "numeric",
    timeZone: tz(),
  }).format(new Date(at));

/** Speaker of each transcript line ("Name: text"), for the self-commitment rule. */
function speakerLines(text: string) {
  return text.split("\n").flatMap((line) => {
    const match = /^([^:\n]{1,60}):\s+(.+)$/u.exec(line.trim());
    return match
      ? [
          {
            speaker: normalizeEvidence(match[1]),
            text: normalizeEvidence(match[2]),
          },
        ]
      : [];
  });
}
function speakerOf(lines: ReturnType<typeof speakerLines>, quote: string) {
  const wanted = normalizeEvidence(quote);
  return lines.find((line) => line.text.includes(wanted))?.speaker;
}
function sameName(speaker: string | undefined, name: string) {
  if (!speaker) return false;
  const full = normalizeEvidence(name);
  return speaker === full || speaker === full.split(" ")[0];
}

/** The open tasks the previous meeting of the same series produced. */
export async function previousMeeting(db: Db, meeting: Meeting) {
  if (!meeting.seriesId) return undefined;
  const [previous] = await db
    .select()
    .from(s.meeting)
    .where(
      and(
        eq(s.meeting.seriesId, meeting.seriesId),
        ne(s.meeting.id, meeting.id),
        sql`${s.meeting.startedAt} < ${meeting.startedAt}`,
        eq(s.meeting.state, "ready"),
      ),
    )
    .orderBy(sql`${s.meeting.startedAt} desc`)
    .limit(1);
  return previous;
}
export async function meetingTasks(db: Db, meeting: Pick<Meeting, "sourceId">) {
  if (!meeting.sourceId) return [];
  const assignee = sql<
    string | null
  >`(select ${s.actor.handle} from ${s.actor} where ${s.actor.id} = ${s.task.assigneeId})`;
  return db
    .select({
      id: s.task.id,
      num: s.task.num,
      title: s.task.title,
      status: s.task.status,
      assigneeId: s.task.assigneeId,
      assignee,
      dueOn: s.task.dueOn,
      project: sql<
        string | null
      >`(select ${s.project.slug} from ${s.project} where ${s.project.id} = ${s.task.projectId})`,
    })
    .from(s.task)
    .where(
      and(eq(s.task.sourceId, meeting.sourceId), ne(s.task.status, "trash")),
    )
    .orderBy(s.task.num);
}

async function loadMeeting(db: Db, source: Source) {
  const id = source.meta?.meetingId;
  if (typeof id !== "string") return undefined;
  const [meeting] = await db
    .select()
    .from(s.meeting)
    .where(eq(s.meeting.id, id));
  return meeting;
}

/**
 * Extraction for a meeting source, run by the source worker. Without a model
 * key or budget the meeting is still filed and a connected agent gets a task
 * to process it through meeting.submit.
 */
export async function extractMeeting(
  ctx: OpContext,
  source: Source,
  attempt?: string,
) {
  const meeting = await loadMeeting(ctx.db, source);
  const usage: UsageRecord[] = [];
  const given = ctx.extractor ?? devExtractor();
  let reason = meeting
    ? await aiUnavailable(ctx.db, ctx.now, process.env, !!given)
    : "Meeting nicht gefunden.";
  let result: ExtractionResult | undefined;
  if (!reason && meeting) {
    try {
      const { projects, ...work } = await catalog(ctx.db, ctx.now);
      const previous = await previousMeeting(ctx.db, meeting);
      const handles = new Map(
        (
          await ctx.db
            .select({ id: s.actor.id, handle: s.actor.handle })
            .from(s.actor)
        ).map((actor) => [actor.id, actor.handle]),
      );
      const extractor = given ?? createExtractor(process.env);
      result = await extractBatches(extractor, {
        source,
        ...work,
        projects: projects.map(({ id: _id, ...project }) => project),
        project: projects.find((project) => project.id === meeting.projectId)
          ?.slug,
        uploader: "zack-ki",
        meetingDate: meeting.startedAt,
        meeting: {
          participants: meeting.participants.map((person) => ({
            name: person.name,
            ...(person.actorId ? { handle: handles.get(person.actorId) } : {}),
            ...(person.external ? { external: true } : {}),
          })),
          previousOpen: previous
            ? (await meetingTasks(ctx.db, previous))
                .filter((task) => task.status !== "done")
                .map(({ num, title, assignee }) => ({ num, title, assignee }))
            : [],
        },
        onUsage: (record) => usage.push(record),
      });
    } catch (error) {
      reason =
        error instanceof OpError
          ? error.message
          : "Die KI-Auswertung ist fehlgeschlagen.";
    }
  }
  await recordUsage(ctx.db, "meeting", usage, source.id).catch(() =>
    console.error("Zack could not record model usage."),
  );
  await finishMeeting(ctx, source.id, attempt, result, reason);
}

/** Writes an extraction result for a meeting, from the model or an agent. */
export async function finishMeeting(
  ctx: OpContext,
  sourceId: string,
  attempt: string | undefined,
  result: ExtractionResult | undefined,
  reason?: string,
) {
  const afterCommit: RunContext["afterCommit"] = [];
  let run: RunContext | undefined;
  const outcome = await writeTransaction(ctx.db, async (db) => {
    const [source] = await db
      .select()
      .from(s.source)
      .where(eq(s.source.id, sourceId))
      .for("update");
    if (
      !source ||
      (attempt !== undefined &&
        (source.status !== "processing" ||
          source.meta?.processingAttempt !== attempt))
    )
      return undefined;
    const meeting = await loadMeeting(db, source);
    const now = ctx.clock?.() ?? new Date();
    const audit = new Audit(db, {
      actorId: ctx.actor.id,
      via: ctx.via,
      op: "meeting.process",
      at: now.toISOString(),
    });
    run = { ...ctx, db, now, audit, afterCommit };
    if (!meeting || meeting.meta.deletedAt) {
      await audit.update("source", source, { status: "ready" });
      await audit.flush("Quelle ohne Meeting abgeschlossen.");
      return audit.events;
    }
    const meta = { ...source.meta };
    delete meta.processingStartedAt;
    if (!result) {
      await handToAgent(run, meeting, reason ?? "KI nicht verfügbar.");
      await audit.update("source", source, {
        status: "failed",
        error: reason ?? null,
        meta,
      });
      await audit.flush("Meeting an einen Agenten übergeben.");
      return audit.events;
    }
    await applyResult(run, meeting, source, result);
    await audit.update("source", source, {
      status: "ready",
      error: null,
      meta,
    });
    await audit.flush("Meeting ausgewertet.");
    return audit.events;
  });
  if (outcome) ctx.bus?.publish(outcome);
  if (run) startJobs(afterCommit, { ...run, db: ctx.db });
  return outcome !== undefined;
}

async function handToAgent(ctx: RunContext, meeting: Meeting, reason: string) {
  const fields: Partial<typeof s.meeting.$inferInsert> = { state: "agent" };
  if (!meeting.meta.agentTask) {
    const title = meeting.restricted
      ? "Vertrauliches Meeting auswerten"
      : `Meeting auswerten: ${meeting.title}`;
    const task = await createTask(ctx, {
      title: Array.from(title).slice(0, 80).join(""),
      body: `Lies das Meeting mit meeting.get (text: true) und reiche das Ergebnis mit meeting.submit ein. ID: ${meeting.id}`,
      assignee: null,
      weight: "easy",
      confirmed: true,
      status: "todo",
    });
    fields.meta = { ...meeting.meta, agentTask: task.num, agentReason: reason };
  } else fields.meta = { ...meeting.meta, agentReason: reason };
  await ctx.audit.update("meeting", meeting, fields);
}

export async function applyResult(
  ctx: RunContext,
  meeting: Meeting,
  source: Source,
  result: ExtractionResult,
) {
  const db = ctx.db;
  const settings = await workspaceSettings(db);
  const { projects } = await catalog(db, ctx.now);
  const bySlug = new Map(projects.map((project) => [project.slug, project]));
  const actorRows = await db
    .select()
    .from(s.actor)
    .where(isNull(s.actor.disabledAt));
  const byHandle = new Map(actorRows.map((actor) => [actor.handle, actor]));
  const ai = await zackAi(db, ctx.audit);
  const normalizedSource = normalizeEvidence(source.text);
  const lines = speakerLines(source.text);
  const validText = (check: () => void) => {
    try {
      check();
      return true;
    } catch {
      return false;
    }
  };

  // Filing: a series that was filed before wins over the model's guess.
  let series: typeof s.meetingSeries.$inferSelect | undefined;
  if (meeting.seriesId)
    [series] = await db
      .select()
      .from(s.meetingSeries)
      .where(eq(s.meetingSeries.id, meeting.seriesId));
  const guessed = result.meeting?.project
    ? bySlug.get(result.meeting.project)
    : undefined;
  const projectId =
    meeting.meta.filedBy && meeting.projectId
      ? meeting.projectId
      : (series?.projectId ?? guessed?.id ?? meeting.projectId ?? null);
  if (series && !series.projectId && projectId)
    await ctx.audit.update("meeting_series", series, { projectId });
  const meetingProject = projects.find((project) => project.id === projectId);

  // Existing tasks: this meeting's own (a late document re-runs) and all open ones.
  const own = await meetingTasks(db, meeting);
  const ownTitles = new Set(own.map((task) => normalizeEvidence(task.title)));
  const open = await db
    .select()
    .from(s.task)
    .where(inArray(s.task.status, [...openStates]));
  const openByTitle = new Map(
    open.map((task) => [normalizeEvidence(task.title), task]),
  );
  const openByNum = new Map(open.map((task) => [task.num, task]));
  const touched = new Set<string>(
    Array.isArray(meeting.meta.touched)
      ? (meeting.meta.touched as string[])
      : [],
  );
  const created: number[] = [];
  const createdFor = new Set<string | null>();
  const participantActor = new Map(
    meeting.participants.flatMap((person) =>
      person.actorId ? [[person.actorId, person] as const] : [],
    ),
  );
  const meetingDay = today({ ...ctx, now: new Date(meeting.startedAt) });
  const todayDate = today(ctx);

  const drafts = [...result.tasks]
    .sort((a, b) => (b.confidence ?? 0) - (a.confidence ?? 0))
    .filter((draft) => hasEvidence(normalizedSource, draft.evidence))
    .filter((draft) =>
      validText(() => {
        checkText(ctx, "title", draft.title, true);
        checkText(ctx, "body", draft.body, true);
      }),
    );
  for (const draft of drafts) {
    const key = normalizeEvidence(draft.title);
    if (ownTitles.has(key)) continue;
    const duplicateNum =
      typeof draft.duplicateOf === "number"
        ? draft.duplicateOf
        : Number.parseInt(
            String(draft.duplicateOf ?? "").replace(/^Z-/iu, ""),
            10,
          );
    const existing =
      openByTitle.get(key) ??
      (Number.isInteger(duplicateNum)
        ? openByNum.get(duplicateNum)
        : undefined);
    if (existing) {
      // Already tracked: leave a note on the task instead of a second one.
      if (!touched.has(existing.id) && existing.sourceId !== source.id) {
        const quote = Array.from(draft.evidence).slice(0, 180).join("");
        await ctx.audit.insert("comment", {
          taskId: existing.id,
          authorId: ai.id,
          kind: "comment",
          body: `Im Meeting „${Array.from(meeting.title).slice(0, 80).join("")}“ am ${shortDate(meeting.startedAt)} erneut besprochen: „${quote}“`,
        });
        touched.add(existing.id);
      }
      continue;
    }
    if (created.length >= maxTasks) break;
    ownTitles.add(key);
    const project =
      draft.project != null ? bySlug.get(draft.project) : meetingProject;
    const person = draft.assigneeAmbiguous
      ? undefined
      : byHandle.get(draft.assignee ?? "");
    const weight = draft.weight ?? "hard";
    const assignee =
      person && !(weight === "hard" && person.kind === "agent")
        ? person
        : undefined;
    const dueOn =
      draft.dueOn &&
      draft.dueOn >= meetingDay &&
      !Number.isNaN(Date.parse(draft.dueOn))
        ? draft.dueOn
        : null;
    // Created at once only when the assignee said it themselves in the
    // meeting; everything else waits for a tap.
    const self =
      settings.meetingTasks === "zusagen" &&
      assignee?.kind === "human" &&
      participantActor.has(assignee.id) &&
      (draft.confidence ?? 0) >= 0.7 &&
      sameName(
        speakerOf(lines, draft.evidence),
        participantActor.get(assignee.id)?.name ?? "",
      );
    const task = await createTask(
      ctx,
      {
        title: draft.title,
        body: draft.body,
        project: project?.slug,
        assignee: assignee?.handle ?? null,
        side: project?.tier === "produkt" ? draft.side : null,
        weight,
        priority: draft.priority,
        dueOn,
        ...(self
          ? {
              confirmed: true,
              status:
                dueOn &&
                dueOn >
                  daysAfter(new Date(`${todayDate}T12:00:00Z`), 2)
                    .toISOString()
                    .slice(0, 10)
                  ? ("backlog" as const)
                  : ("todo" as const),
            }
          : {}),
      },
      { id: source.id, draft: !self, extractorId: ai.id, quiet: true },
    );
    await ctx.audit.insert("comment", {
      taskId: task.id,
      authorId: ai.id,
      kind: "comment",
      body: draft.evidence,
    });
    created.push(task.num);
    createdFor.add(assignee?.kind === "human" ? assignee.id : null);
  }

  const summary: s.MeetingSummary = {
    decisions: (result.meeting?.decisions ?? []).slice(0, 3),
    open: (result.meeting?.open ?? []).slice(0, 2),
  };
  const tasksNow = await meetingTasks(db, meeting);
  const concerned = new Set<string | null>(
    meetingProject ? [meetingProject.id] : [],
  );
  for (const task of tasksNow)
    if (task.project) concerned.add(bySlug.get(task.project)?.id ?? null);
  if (!concerned.size) concerned.add(null);

  // One dated entry per project the meeting concerned; restricted meetings stay off the timeline.
  if (!meeting.restricted) {
    const body = [...summary.decisions, ...summary.open]
      .join(" · ")
      .slice(0, 300);
    const entries = await db
      .select()
      .from(s.timelineEntry)
      .where(eq(s.timelineEntry.sourceId, source.id));
    for (const project of concerned) {
      const values = {
        title: Array.from(meeting.title).slice(0, 100).join(""),
        body: body || null,
      };
      const entry = entries.find((row) => row.projectId === project);
      if (entry) await ctx.audit.update("timeline", entry, values);
      else
        await ctx.audit.insert("timeline", {
          ...values,
          kind: "meeting",
          level: 2,
          projectId: project,
          sourceId: source.id,
          at: meeting.startedAt,
          actorId: ai.id,
        });
    }
  }

  // A re-run (late document, agent submit after a model run) only tells the
  // people who got something new.
  const fresh = !meeting.meta.processedAt;
  const updated = await ctx.audit.update("meeting", meeting, {
    state: "ready",
    summary,
    projectId,
    meta: {
      ...meeting.meta,
      touched: [...touched],
      ...(created.length || fresh
        ? { processedAt: ctx.now.toISOString() }
        : {}),
    },
  });
  if (source.projectId !== projectId)
    await db
      .update(s.source)
      .set({ projectId })
      .where(eq(s.source.id, source.id));
  if (fresh || created.length)
    await deliverCards(
      ctx,
      updated,
      tasksNow.length,
      fresh || createdFor.has(null) ? undefined : createdFor,
    );
}

/** One card per participant who uses Zack: the digest instead of one card per task. */
async function deliverCards(
  ctx: RunContext,
  meeting: Meeting,
  taskCount: number,
  /** Only these people (a re-run with new tasks for them); all when unset. */
  only?: Set<string | null>,
) {
  const fresh = !only;
  const recipients = new Set(
    meeting.participants.flatMap((person) =>
      person.actorId && !person.external ? [person.actorId] : [],
    ),
  );
  if (typeof meeting.meta.sharedBy === "string")
    recipients.add(meeting.meta.sharedBy);
  if (!recipients.size) return;
  const humans = await ctx.db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(
      and(
        inArray(s.actor.id, [...recipients]),
        eq(s.actor.kind, "human"),
        isNull(s.actor.disabledAt),
      ),
    );
  const unread = await ctx.db
    .select({ actorId: s.inboxItem.actorId })
    .from(s.inboxItem)
    .where(
      and(
        eq(s.inboxItem.meetingId, meeting.id),
        eq(s.inboxItem.kind, "meeting"),
        isNull(s.inboxItem.clearedAt),
      ),
    );
  const has = new Set(unread.map((row) => row.actorId));
  const push = ctx.push ?? configuredPush;
  const decisions = meeting.summary?.decisions.length ?? 0;
  for (const { id } of humans) {
    if (has.has(id) || (only && !only.has(id))) continue;
    await ctx.audit.insert("inbox_item", {
      actorId: id,
      kind: "meeting",
      meetingId: meeting.id,
      title: fresh ? meeting.title : `Nachtrag: ${meeting.title}`,
    });
    if (push)
      ctx.afterCommit.push((db) =>
        sendPush(db, push, id, {
          title: `Meeting: ${Array.from(meeting.title).slice(0, 60).join("")}`,
          body: `${taskCount} Aufgaben · ${decisions} Entscheidungen`,
          path: `/meetings/${meeting.id}`,
          tag: `zack-meeting-${meeting.id}`,
        }),
      );
  }
}

export const openTaskStates = notInArray(s.task.status, ["done", "trash"]);
