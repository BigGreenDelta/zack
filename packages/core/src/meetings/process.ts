import {
  and,
  desc,
  eq,
  inArray,
  isNull,
  ne,
  notInArray,
  or,
  sql,
} from "drizzle-orm";
import {
  extractBatches,
  hasEvidence,
  normalizeEvidence,
} from "../ai/batches.ts";
import type { ExtractionResult } from "../ai/index.ts";
import { AiUnavailable } from "../ai/run.ts";
import { type Db, writeTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { conflict, OpError } from "../errors.ts";
import { Audit } from "../events.ts";
import { ensureAiActor } from "../ops/ai-actor.ts";
import type { OpContext, RunContext } from "../ops/define.ts";
import { checkText, daysAfter, today } from "../ops/fields.ts";
import { catalog, startJobs } from "../ops/sources.ts";
import { createTask } from "../ops/tasks.ts";
import { configuredPush, sendPush } from "../push.ts";
import { meetingModel } from "./model.ts";
import { deciders } from "./visibility.ts";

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
/**
 * The tasks a meeting produced: linked by its source, or (a restricted
 * meeting's, which carry no link anyone could follow) by their proposal.
 */
export async function meetingTasks(
  db: Db,
  meeting: Pick<Meeting, "id" | "sourceId">,
) {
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
      and(
        or(
          meeting.sourceId ? eq(s.task.sourceId, meeting.sourceId) : undefined,
          sql`${s.task.id} in (select ${s.meetingProposal.taskId} from ${s.meetingProposal} where ${s.meetingProposal.meetingId} = ${meeting.id} and ${s.meetingProposal.kind} = 'task')`,
        ),
        ne(s.task.status, "trash"),
      ),
    )
    .orderBy(s.task.num);
}

/** The meeting that owns a source: only its stored sourceId links them. */
export async function loadMeeting(db: Db, source: Pick<Source, "id">) {
  const [meeting] = await db
    .select()
    .from(s.meeting)
    .where(eq(s.meeting.sourceId, source.id));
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
  const model = meeting
    ? meetingModel(ctx.db, ctx.extractor)
    : { reason: "Meeting nicht gefunden." };
  let reason = "reason" in model ? model.reason : undefined;
  let result: ExtractionResult | undefined;
  if (meeting && "extractor" in model) {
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
      result = await extractBatches(model.extractor, {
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
      });
    } catch (error) {
      reason =
        error instanceof OpError || error instanceof AiUnavailable
          ? error.message
          : "Die KI-Auswertung ist fehlgeschlagen.";
    }
  }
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
    // A document arrived while this attempt ran (the meeting went back to
    // waiting): keep what this attempt found, then read the newer text.
    const newer = meeting.state === "waiting";
    if (newer) {
      if (result)
        await applyResult(run, meeting, source, result, { waiting: true });
      await audit.update("source", source, { status: "held", meta });
      await audit.flush("Meeting wartet auf das neuere Dokument.");
      return audit.events;
    }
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
    const task = await createTask(
      ctx,
      {
        title: Array.from(title).slice(0, 80).join(""),
        body: `Lies das Meeting mit meeting.get (text: true) und reiche das Ergebnis mit meeting.submit ein. ID: ${meeting.id}`,
        assignee: null,
        weight: "easy",
        confirmed: true,
        status: "todo",
      },
      // Like the AI core's hand-over (ai/handoff.ts): confirmed by the server,
      // so it is open for any agent, but the work goes to meeting.submit as
      // proposals, never as one draft per item.
      meeting.sourceId ? { id: meeting.sourceId, draft: false } : undefined,
    );
    fields.meta = { ...meeting.meta, agentTask: task.num, agentReason: reason };
  } else fields.meta = { ...meeting.meta, agentReason: reason };
  await ctx.audit.update("meeting", meeting, fields);
}

/** A real calendar day (2099-02-30 is not), or null. */
export function realDate(value: string | null | undefined) {
  if (!value || !/^\d{4}-\d{2}-\d{2}$/u.test(value)) return null;
  const date = new Date(`${value}T12:00:00Z`);
  return !Number.isNaN(date.getTime()) &&
    date.toISOString().slice(0, 10) === value
    ? value
    : null;
}

/**
 * Turns an extraction into proposals. Nothing here becomes real: a task, a
 * comment on an existing task or a decision in the Verlauf exists only after
 * a person accepts it (meeting.accept). Every proposal keeps a stable key (its
 * quote, or the task it updates), so a re-run never brings back what was
 * accepted or discarded, and a reworded title is the same proposal.
 */
export async function applyResult(
  ctx: RunContext,
  meeting: Meeting,
  source: Source,
  result: ExtractionResult,
  options: { waiting?: boolean } = {},
) {
  const db = ctx.db;
  const { projects } = await catalog(db, ctx.now);
  const bySlug = new Map(projects.map((project) => [project.slug, project]));
  const actorRows = await db
    .select()
    .from(s.actor)
    .where(isNull(s.actor.disabledAt));
  const byHandle = new Map(actorRows.map((actor) => [actor.handle, actor]));
  const normalizedSource = normalizeEvidence(source.text);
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
  // A person's filing, also "no project", is never undone by a later read.
  const projectId = meeting.meta.filedBy
    ? meeting.projectId
    : series?.filedBy
      ? series.projectId
      : (series?.projectId ?? guessed?.id ?? meeting.projectId ?? null);
  if (series && !series.projectId && !series.filedBy && projectId)
    await ctx.audit.update("meeting_series", series, { projectId });
  const meetingProject = projects.find((project) => project.id === projectId);

  const known = await db
    .select()
    .from(s.meetingProposal)
    .where(eq(s.meetingProposal.meetingId, meeting.id));
  const keys = new Set(known.map((row) => `${row.kind}:${row.key}`));
  const titles = new Set(known.map((row) => `${row.kind}:${row.titleKey}`));
  const seen = (kind: string, key: string, titleKey: string) =>
    keys.has(`${kind}:${key}`) || titles.has(`${kind}:${titleKey}`);
  const remember = (kind: string, key: string, titleKey: string) => {
    keys.add(`${kind}:${key}`);
    titles.add(`${kind}:${titleKey}`);
  };
  const open = await db
    .select()
    .from(s.task)
    .where(inArray(s.task.status, [...openStates]));
  const openByTitle = new Map(
    open.map((task) => [normalizeEvidence(task.title), task]),
  );
  const openByNum = new Map(open.map((task) => [task.num, task]));
  const people = new Set(deciders(meeting));
  const meetingDay = today({ ...ctx, now: new Date(meeting.startedAt) });
  const fresh: (typeof s.meetingProposal.$inferSelect)[] = [];
  let tasks = known.filter((row) => row.kind === "task").length;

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
    const titleKey = normalizeEvidence(draft.title);
    const evidence = Array.from(draft.evidence).slice(0, 500).join("");
    const duplicateNum =
      typeof draft.duplicateOf === "number"
        ? draft.duplicateOf
        : Number.parseInt(
            String(draft.duplicateOf ?? "").replace(/^Z-/iu, ""),
            10,
          );
    const existing =
      openByTitle.get(titleKey) ??
      (Number.isInteger(duplicateNum)
        ? openByNum.get(duplicateNum)
        : undefined);
    if (existing) {
      // Already tracked: propose a note on that task instead of a twin.
      if (existing.sourceId === source.id) continue;
      if (seen("update", existing.id, existing.id)) continue;
      remember("update", existing.id, existing.id);
      fresh.push(
        await ctx.audit.insert("meeting_proposal", {
          meetingId: meeting.id,
          kind: "update",
          key: existing.id,
          titleKey: existing.id,
          payload: {
            title: existing.title,
            taskId: existing.id,
            taskNum: existing.num,
            evidence,
            // What the task's readers will see; a restricted meeting's note
            // names neither the meeting nor its day.
            note: meeting.restricted
              ? "Erneut besprochen."
              : `Im Meeting „${Array.from(meeting.title).slice(0, 80).join("")}“ am ${shortDate(meeting.startedAt)} erneut besprochen: „${Array.from(evidence).slice(0, 180).join("")}“`,
          },
        }),
      );
      continue;
    }
    const key = normalizeEvidence(draft.evidence);
    if (seen("task", key, titleKey)) continue;
    if (tasks >= maxTasks) continue;
    tasks++;
    remember("task", key, titleKey);
    // A project the model named for this task stays; otherwise the task
    // follows the meeting's filing until it is accepted.
    const inherit = draft.project == null;
    const project = inherit ? meetingProject : bySlug.get(draft.project ?? "");
    const named = draft.assigneeAmbiguous
      ? undefined
      : byHandle.get(draft.assignee ?? "");
    // Only someone verified to have taken part gets the work; a name the
    // transcript drops in is kept in the text, unassigned.
    const person = named && people.has(named.id) ? named : undefined;
    const weight = draft.weight ?? "hard";
    const assignee =
      person && !(weight === "hard" && person.kind === "agent")
        ? person
        : undefined;
    const body =
      named && !person
        ? `${draft.body ? `${draft.body}\n\n` : ""}Im Meeting genannt: @${named.handle}`
        : (draft.body ?? null);
    const dueOn = realDate(draft.dueOn);
    fresh.push(
      await ctx.audit.insert("meeting_proposal", {
        meetingId: meeting.id,
        kind: "task",
        key,
        titleKey,
        // The assignee decides when they took part; otherwise anyone who did.
        assigneeId: assignee && people.has(assignee.id) ? assignee.id : null,
        payload: {
          title: draft.title,
          body,
          assignee: assignee?.handle ?? null,
          project: project?.slug ?? null,
          ...(inherit ? { inherit: true } : {}),
          dueOn: dueOn && dueOn >= meetingDay ? dueOn : null,
          weight,
          priority: draft.priority ?? null,
          side: project?.tier === "produkt" ? (draft.side ?? null) : null,
          evidence,
        },
      }),
    );
  }
  for (const decision of result.meeting?.decisions ?? []) {
    if (!hasEvidence(normalizedSource, decision.evidence)) continue;
    const key = normalizeEvidence(decision.evidence);
    const titleKey = normalizeEvidence(decision.text);
    if (seen("decision", key, titleKey)) continue;
    remember("decision", key, titleKey);
    fresh.push(
      await ctx.audit.insert("meeting_proposal", {
        meetingId: meeting.id,
        kind: "decision",
        key,
        titleKey,
        payload: {
          title: decision.text,
          evidence: Array.from(decision.evidence).slice(0, 500).join(""),
        },
      }),
    );
  }

  const summary: s.MeetingSummary = {
    // Only accepted decisions; open questions are the model's reading.
    decisions: meeting.summary?.decisions ?? [],
    open: (result.meeting?.open ?? meeting.summary?.open ?? []).slice(0, 2),
  };
  const first = !meeting.meta.processedAt;
  const updated = await ctx.audit.update("meeting", meeting, {
    state: options.waiting ? "waiting" : "ready",
    summary,
    projectId,
    meta: {
      ...meeting.meta,
      ...(fresh.length || first ? { processedAt: ctx.now.toISOString() } : {}),
    },
  });
  if (source.projectId !== projectId)
    await db
      .update(s.source)
      .set({ projectId })
      .where(eq(s.source.id, source.id));
  if (fresh.length) await deliverCards(ctx, updated, fresh, !first);
}

/** The people who decide on a meeting's proposals: its deciders, else the owners. */
async function recipients(ctx: RunContext, meeting: Meeting) {
  const ids = deciders(meeting);
  const humans = ids.length
    ? await ctx.db
        .select({ id: s.actor.id })
        .from(s.actor)
        .where(
          and(
            inArray(s.actor.id, ids),
            eq(s.actor.kind, "human"),
            isNull(s.actor.disabledAt),
          ),
        )
    : [];
  if (humans.length || meeting.audience) return humans.map((row) => row.id);
  const owners = await ctx.db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(and(eq(s.actor.role, "owner"), isNull(s.actor.disabledAt)));
  return owners.map((row) => row.id);
}

/**
 * One card per person with something to decide: the meeting with its
 * proposals inside, never one card per proposal. People with nothing to
 * decide get no card.
 */
async function deliverCards(
  ctx: RunContext,
  meeting: Meeting,
  fresh: (typeof s.meetingProposal.$inferSelect)[],
  late: boolean,
) {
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
  for (const id of await recipients(ctx, meeting)) {
    // A card, its title and its push only for people who may see the meeting.
    if (meeting.audience && !meeting.audience.includes(id)) continue;
    const mine = fresh.filter(
      (row) => row.assigneeId === null || row.assigneeId === id,
    ).length;
    if (!mine || has.has(id)) continue;
    await ctx.audit.insert("inbox_item", {
      actorId: id,
      kind: "meeting",
      meetingId: meeting.id,
      title: late ? `Nachtrag: ${meeting.title}` : meeting.title,
    });
    if (push)
      ctx.afterCommit.push((db) =>
        sendPush(db, push, id, {
          title: `Meeting: ${Array.from(meeting.title).slice(0, 60).join("")}`,
          body: mine === 1 ? "1 Vorschlag" : `${mine} Vorschläge`,
          path: `/meetings/${meeting.id}`,
          tag: `zack-meeting-${meeting.id}`,
        }),
      );
  }
}

/** Proposals this person may decide on: theirs, and the unassigned ones if they decide for the meeting. */
export function proposalsFor(
  meeting: Meeting,
  actor: Pick<typeof s.actor.$inferSelect, "id" | "role" | "kind">,
) {
  const decider =
    deciders(meeting).includes(actor.id) ||
    (actor.role === "owner" && actor.kind === "human");
  return decider
    ? or(
        eq(s.meetingProposal.assigneeId, actor.id),
        isNull(s.meetingProposal.assigneeId),
      )
    : eq(s.meetingProposal.assigneeId, actor.id);
}

/** A person's own wording for a proposal, replacing the generated text. */
export type Wording = { title?: string; body?: string | null };

/**
 * Accepts or discards proposals; accepted ones become real here and only
 * here. Accepting is publishing: what the person accepted (their wording, or
 * the proposal as shown) is what the team sees. A restricted meeting's task
 * carries no link to the meeting or its source, and no quote.
 */
export async function decideProposals(
  ctx: RunContext,
  meeting: Meeting,
  rows: (typeof s.meetingProposal.$inferSelect)[],
  accept: boolean,
  wording: Map<string, Wording> = new Map(),
) {
  const ai = await ensureAiActor(ctx.db, ctx.audit);
  const day = shortDate(meeting.startedAt);
  const name = Array.from(meeting.title).slice(0, 80).join("");
  const [filed] = meeting.projectId
    ? await ctx.db
        .select({ slug: s.project.slug })
        .from(s.project)
        .where(eq(s.project.id, meeting.projectId))
    : [];
  const done: { id: string; kind: string; task: number | null }[] = [];
  const decisions: (typeof s.meetingProposal.$inferSelect)[] = [];
  const touched = new Set<string>(
    Array.isArray(meeting.meta.touched)
      ? (meeting.meta.touched as string[])
      : [],
  );
  for (const row of rows) {
    let taskId: string | null = null;
    let num: number | null = null;
    const own = wording.get(row.id);
    let payload = row.payload;
    if (accept && row.kind === "task") {
      const p = { ...row.payload, ...own };
      const dueOn = realDate(p.dueOn);
      const project = p.inherit ? filed?.slug : p.project;
      const task = await createTask(
        ctx,
        {
          title: p.title,
          body: p.body ?? undefined,
          project: project ?? undefined,
          assignee: p.assignee ?? null,
          side: p.side ?? null,
          weight: p.weight ?? "hard",
          priority: p.priority ?? undefined,
          dueOn,
          confirmed: true,
          status:
            dueOn &&
            dueOn >
              daysAfter(new Date(`${today(ctx)}T12:00:00Z`), 2)
                .toISOString()
                .slice(0, 10)
              ? "backlog"
              : "todo",
        },
        meeting.sourceId && !meeting.restricted
          ? { id: meeting.sourceId, draft: false, extractorId: ai.id }
          : undefined,
      );
      if (!meeting.restricted)
        await ctx.audit.insert("comment", {
          taskId: task.id,
          authorId: ai.id,
          kind: "comment",
          body: `Aus dem Meeting „${name}“ am ${day}: „${row.payload.evidence}“`,
        });
      payload = { ...payload, ...own };
      taskId = task.id;
      num = task.num;
    }
    if (accept && row.kind === "update" && row.payload.taskId) {
      const [task] = await ctx.db
        .select()
        .from(s.task)
        .where(eq(s.task.id, row.payload.taskId))
        .for("update");
      // A note on a task that is gone or closed did nothing: say so, and
      // leave the proposal open to discard (or accept after reopening).
      if (!task || !openStates.some((state) => state === task.status))
        conflict(
          `Z-${row.payload.taskNum} ist inzwischen ${
            !task
              ? "gelöscht"
              : task.status === "trash"
                ? "im Papierkorb"
                : "erledigt"
          }: verwirf diesen Vorschlag oder öffne die Aufgabe wieder.`,
          "Discard this proposal (meeting.discard with its ID), or reopen the task and accept again.",
        );
      const quote = Array.from(row.payload.evidence).slice(0, 180).join("");
      const body =
        own?.body ??
        row.payload.note ??
        (meeting.restricted
          ? "Erneut besprochen."
          : `Im Meeting „${name}“ am ${day} erneut besprochen: „${quote}“`);
      const note = await ctx.audit.insert("comment", {
        taskId: task.id,
        authorId: meeting.restricted ? ctx.actor.id : ai.id,
        kind: "comment",
        body,
      });
      touched.add(task.id);
      payload = { ...payload, note: body, commentId: note.id };
      taskId = task.id;
      num = task.num;
    }
    if (accept && row.kind === "decision") decisions.push(row);
    await ctx.audit.update("meeting_proposal", row, {
      state: accept ? "accepted" : "discarded",
      payload,
      taskId,
      decidedBy: ctx.actor.id,
      decidedAt: ctx.now.toISOString(),
    });
    done.push({ id: row.id, kind: row.kind, task: num });
  }
  let current = meeting;
  if (decisions.length || touched.size)
    current = await ctx.audit.update("meeting", meeting, {
      summary: {
        decisions: [
          ...(meeting.summary?.decisions ?? []),
          ...decisions.map((row) => row.payload.title),
        ].slice(-5),
        open: meeting.summary?.open ?? [],
      },
      meta: { ...meeting.meta, touched: [...touched] },
    });
  await fileDecisions(ctx, current, decisions);
  await settleCards(ctx, current, accept);
  return done;
}

/**
 * Accepted decisions go into the project page's Verlauf (the wiki's memory,
 * like doc.remember), one entry each with the quote they rest on. A
 * restricted meeting, a meeting without a project and a project without a
 * page keep them on the meeting entry only.
 */
async function fileDecisions(
  ctx: RunContext,
  meeting: Meeting,
  rows: (typeof s.meetingProposal.$inferSelect)[],
) {
  if (!rows.length || meeting.restricted || !meeting.projectId) return;
  const [page] = await ctx.db
    .select({ id: s.doc.id })
    .from(s.doc)
    .where(
      and(
        eq(s.doc.projectId, meeting.projectId),
        isNull(s.doc.archivedAt),
        eq(s.doc.draft, false),
      ),
    )
    .orderBy(
      sql`case when ${s.doc.kind} = 'entity' then 0 else 1 end`,
      desc(s.doc.updatedAt),
    )
    .limit(1);
  if (!page) return;
  for (const row of rows)
    await ctx.audit.insert("doc_entry", {
      docId: page.id,
      at: meeting.startedAt,
      kind: "decision",
      text: row.payload.title,
      source: `meeting:${meeting.startedAt.slice(0, 10)}`,
      sourceRef: meeting.id,
      quote: Array.from(row.payload.evidence).slice(0, 500).join("") || null,
      actorId: ctx.actor.id,
    });
}

/** Clears the meeting card of everyone who has nothing left to decide. */
export async function settleCards(
  ctx: RunContext,
  meeting: Meeting,
  accepted: boolean,
) {
  if (meeting.state === "asking") return;
  const items = await ctx.db
    .select()
    .from(s.inboxItem)
    .where(
      and(
        eq(s.inboxItem.meetingId, meeting.id),
        eq(s.inboxItem.kind, "meeting"),
        isNull(s.inboxItem.clearedAt),
      ),
    );
  for (const item of items) {
    const [left] = await ctx.db
      .select({ count: sql<number>`count(*)`.mapWith(Number) })
      .from(s.meetingProposal)
      .where(
        and(
          eq(s.meetingProposal.meetingId, meeting.id),
          eq(s.meetingProposal.state, "open"),
          or(
            eq(s.meetingProposal.assigneeId, item.actorId),
            isNull(s.meetingProposal.assigneeId),
          ),
        ),
      );
    if (left?.count) continue;
    await ctx.audit.update("inbox_item", item, {
      clearedAt: ctx.now.toISOString(),
      action:
        item.actorId === ctx.actor.id
          ? accepted
            ? "accepted"
            : "discarded"
          : "settled",
    });
  }
}

export const openTaskStates = notInArray(s.task.status, ["done", "trash"]);
