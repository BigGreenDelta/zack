import { randomUUID } from "node:crypto";
import { formatDate, t } from "@zack/i18n";
import {
  and,
  count,
  desc,
  eq,
  getTableColumns,
  gte,
  inArray,
  isNull,
  not,
  or,
  sql,
} from "drizzle-orm";
import { z } from "zod";
import { homeOf, keepHome } from "../acl/extraction.ts";
import { lockedFor, readFor } from "../acl/recipients.ts";
import { describeOp } from "../agent/labels.ts";
import {
  extractBatches,
  hasEvidence,
  normalizeEvidence,
} from "../ai/batches.ts";
import { handToAgent, settleHandoff } from "../ai/handoff.ts";
import { createExtractor, type ExtractionResult } from "../ai/index.ts";
import { AiUnavailable } from "../ai/run.ts";
import { isAreaOn, readAreas } from "../areas.ts";
import { audioFormat } from "../audio.ts";
import { queueFiling, resumeFiling } from "../chores/filing.ts";
import { logEarlier } from "../chores/history.ts";
import { settlePersonal } from "../chores/personal.ts";
import { pagesFrom, savedChats, sourceUrl } from "../chores/saved.ts";
import { resumeWiki } from "../chores/wiki.ts";
import { type Db, writeTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { conflict, forbidden, found, OpError, validation } from "../errors.ts";
import { Audit } from "../events.ts";
import { maxVoiceSize, tooLargeText } from "../file-limit.ts";
import { resolvedWorkspaceLanguage } from "../language.ts";
import { startMeeting } from "../meetings/arrive.ts";
import { extractMeeting, loadMeeting } from "../meetings/process.ts";
import { sourceVisible } from "../meetings/visibility.ts";
import { duplicateNumbers } from "../task-text.ts";
import { fieldLimits } from "../text-limits.ts";
import { voiceFailureFor, voiceFailureText } from "../voice-failure.ts";
import { aiIdentity, ensureAiActor } from "./ai-actor.ts";
import {
  defineOp,
  idempotencyKey,
  type OpContext,
  type RunContext,
} from "./define.ts";
import {
  body,
  checkText,
  datetime,
  daysAfter,
  getProject,
  limit,
  offset,
  projectRef,
  recordId,
  stamp,
  title,
  today,
} from "./fields.ts";
import { notifyIdeaInbox } from "./ideas.ts";
import { whoPicksUp } from "./person-agent.ts";
import { proposePortfolio } from "./portfolio-fields.ts";
import {
  AlreadyThere,
  alreadyThereNote,
  createTask,
  taskAssignment,
  taskPlacement,
} from "./tasks.ts";
import {
  processVoice,
  speakerLanguage,
  transcriberFor,
  transcriptionUnavailable,
} from "./voice.ts";

type Source = typeof s.source.$inferSelect;
const openStates = ["draft", "backlog", "todo", "doing", "review"] as const;
const activeJobs = new Set<string>();

/** The agent turn a source was ingested for: its drafts become that turn's buttons. */
type AgentOrigin = { sessionId: string; turnId: string; requesterId: string };
function agentOrigin(meta: Record<string, unknown> | null | undefined) {
  const value = meta?.agent as Partial<AgentOrigin> | undefined;
  return typeof value?.sessionId === "string" &&
    typeof value.turnId === "string" &&
    typeof value.requesterId === "string"
    ? (value as AgentOrigin)
    : undefined;
}

function metaString(source: Source, key: string) {
  const value = source.meta?.[key];
  return typeof value === "string" ? value : undefined;
}

/**
 * What a model may know, and where its results may go: the tasks this person
 * (or agent) sees, and the projects they may change, with the source's own.
 */
export async function catalog(
  db: Db,
  now: Date,
  reader: string,
  own: string | null,
) {
  // One after the other: in a transaction they share a connection.
  const locked = await lockedFor(db, reader);
  const tasks = await readFor(db, reader, (db) =>
    db
      .select({ num: s.task.num, title: s.task.title, status: s.task.status })
      .from(s.task)
      .where(
        or(
          inArray(s.task.status, openStates),
          and(
            eq(s.task.status, "done"),
            gte(s.task.doneAt, daysAfter(now, -14).toISOString()),
          ),
        ),
      ),
  );
  const [projects, actors] = await Promise.all([
    db
      .select({
        id: s.project.id,
        slug: s.project.slug,
        name: s.project.name,
        tier: s.project.tier,
        focus: s.project.focus,
        statusText: s.project.statusText,
      })
      .from(s.project)
      .where(isNull(s.project.archivedAt)),
    db
      .select({
        handle: s.actor.handle,
        name: s.actor.name,
        kind: s.actor.kind,
      })
      .from(s.actor)
      .where(and(isNull(s.actor.disabledAt), not(aiIdentity))),
  ]);
  const titles = (status: "open" | "done") =>
    tasks
      .filter((task) => (task.status === "done") === (status === "done"))
      .map(({ num, title }) => ({ num, title }));
  return {
    openTasks: titles("open"),
    recentDoneTasks: titles("done"),
    projects: projects.filter(({ id }) => id === own || !locked.has(id)),
    actors,
  };
}

async function processSource(ctx: OpContext, source: Source) {
  const attempt = metaString(source, "processingAttempt");
  const key = `${source.id}:${attempt ?? ""}`;
  if (activeJobs.has(key)) return;
  activeJobs.add(key);

  try {
    const [current] = await ctx.db
      .select()
      .from(s.source)
      .where(eq(s.source.id, source.id));
    if (
      current?.status !== "processing" ||
      metaString(current, "processingAttempt") !== attempt
    )
      return;
    if (current.meta?.slackJobId && !(await isAreaOn(ctx.db, "slack"))) return;
    if (current.kind === "voice") await processVoice(ctx, current);
    else await extractSource(ctx, current, attempt);
  } finally {
    activeJobs.delete(key);
  }
}

async function extractSource(ctx: OpContext, source: Source, attempt?: string) {
  // Meetings use the same worker with their own rules for what is created.
  const meeting = await loadMeeting(ctx.db, source);
  if (meeting) {
    // Switched off meanwhile: no model call. The meeting waits again and
    // the scheduler resumes it once the area is back on.
    if (!(await isAreaOn(ctx.db, "meetings")))
      return pauseMeeting(ctx, source, attempt);
    return extractMeeting(ctx, source, attempt);
  }
  async function finish(result?: ExtractionResult, error?: string) {
    let stopped = false;
    const afterCommit: ((db: Db) => Promise<void>)[] = [];
    const events = await writeTransaction(ctx.db, async (db) => {
      const [current] = await db
        .select()
        .from(s.source)
        .where(eq(s.source.id, source.id));
      if (
        current?.status !== "processing" ||
        metaString(current, "processingAttempt") !== attempt
      )
        return [];
      // A stopped turn gets no drafts: Stop and this result serialise on the
      // session row, so a turn reported stopped never gains drafts later.
      if (current.meta?.slackJobId && !(await isAreaOn(db, "slack"))) return [];
      const origin = agentOrigin(current.meta);
      if (origin) {
        const [session] = await db
          .select({
            at: s.agentSession.stopRequestedAt,
            meta: s.agentSession.meta,
            journal: s.agentSession.journal,
          })
          .from(s.agentSession)
          .where(eq(s.agentSession.id, origin.sessionId))
          .for("update");
        const stops = session?.meta?.stopped as
          | Record<string, unknown>
          | undefined;
        if (
          !session ||
          stops?.[origin.turnId] ||
          (session.at && session.meta?.stopTurn === origin.turnId) ||
          session.journal.turns[origin.turnId]?.stopped
        ) {
          result = undefined;
          error = "Angehalten.";
          stopped = true;
        }
      }
      const made: { num: number; title: string }[] = [];
      const now = ctx.clock?.() ?? new Date();
      const author = await settlePersonal(db, current, !!result);
      const audit = new Audit(db, {
        actorId: author ?? ctx.actor.id,
        via: ctx.via,
        op: "source.ingest",
        at: now.toISOString(),
      });
      const run = { ...ctx, now, db, audit, afterCommit };
      const meta = { ...current.meta };
      delete meta.processingStartedAt;
      if (result) {
        const { projects, actors, openTasks, recentDoneTasks } = await catalog(
          db,
          now,
          ctx.actor.id,
          source.projectId,
        );
        const projectBySlug = new Map(
          projects.map((project) => [project.slug, project]),
        );
        const defaultProject = projects.find(
          (project) => project.id === source.projectId,
        );
        const home =
          (await homeOf(db, ctx.actor.id, source.projectId)) ??
          (author && (await homeOf(db, author, source.projectId)));
        if (home) result = keepHome(result, defaultProject);
        const actorByHandle = new Map(
          actors.map((actor) => [actor.handle, actor]),
        );
        const seen = new Set(
          [...openTasks, ...recentDoneTasks].map((task) =>
            normalizeEvidence(task.title),
          ),
        );
        const openNumbers = new Set(openTasks.map((task) => task.num));
        const normalizedSource = normalizeEvidence(source.text);
        const validText = (validate: () => void) => {
          try {
            validate();
            return true;
          } catch (error) {
            if (error instanceof OpError && error.code === "validation")
              return false;
            throw error;
          }
        };
        const drafts = result.tasks.filter((draft) => {
          const key = normalizeEvidence(draft.title);
          if (!hasEvidence(normalizedSource, draft.evidence) || seen.has(key))
            return false;
          if (
            !validText(() => {
              checkText(run, "title", draft.title, true);
              checkText(run, "body", draft.body, true);
            })
          )
            return false;
          seen.add(key);
          return true;
        });

        const areas = await readAreas(db);
        const ideaDrafts = (areas.ideas ? (result.ideas ?? []) : []).filter(
          (draft) => {
            if (!hasEvidence(normalizedSource, draft.evidence)) return false;
            return validText(() => {
              checkText(run, "ideaTitle", draft.title, true);
              checkText(run, "ideaShort", draft.summary, true);
            });
          },
        );

        const linkedProjects = new Set<string>();
        const duplicates: Record<string, number> = {};
        const suggestedWins = new Map<
          string,
          NonNullable<ExtractionResult["wins"]>[number]
        >();
        if (areas.asse && source.kind === "transcript")
          for (const win of result.wins ?? []) {
            const key = normalizeEvidence(win.evidence);
            if (
              !suggestedWins.has(key) &&
              hasEvidence(normalizedSource, win.evidence)
            )
              suggestedWins.set(key, win);
          }
        let aiActor: { id: string } | undefined;
        if (drafts.length || ideaDrafts.length || suggestedWins.size) {
          aiActor = await ensureAiActor(db, audit);
        }
        for (const win of suggestedWins.values()) {
          const project =
            (win.project ? projectBySlug.get(win.project) : undefined) ??
            defaultProject;
          await proposePortfolio(
            run,
            {
              op: "win.add",
              sourceId: source.id,
              evidence: win.evidence,
              input: {
                sentence: win.sentence,
                kind: win.kind,
                at: today({ ...run, now: new Date(source.occurredAt) }),
                ...(project ? { of: `project:${project.slug}` } : {}),
              },
              base: {},
              title: win.sentence,
              preview: "",
            },
            ctx.actor.ownerId ?? ctx.actor.id,
            aiActor?.id,
          );
          const wsLanguage = await resolvedWorkspaceLanguage(db);
          await audit.flush(
            t(wsLanguage, "serverErrors.auditSourceWinSuggested"),
          );
        }
        const alreadyThere: string[] = [];
        const duplicateNumber = await duplicateNumbers(db, drafts.slice(0, 7));
        for (const draft of drafts.slice(0, 7)) {
          const project =
            draft.project === undefined
              ? defaultProject
              : projectBySlug.get(draft.project ?? "");
          const assignee = draft.assigneeAmbiguous
            ? undefined
            : actorByHandle.get(draft.assignee ?? "");
          const weight = draft.weight ?? "hard";
          let task: Awaited<ReturnType<typeof createTask>>;
          try {
            task = await createTask(
              run,
              {
                title: draft.title,
                body: draft.body,
                project: project?.slug,
                assignee:
                  weight === "hard" && assignee?.kind === "agent"
                    ? null
                    : (assignee?.handle ?? null),
                side: project?.tier === "produkt" ? draft.side : null,
                weight,
                priority: draft.priority,
              },
              { id: source.id, draft: true, extractorId: aiActor?.id },
            );
          } catch (error) {
            // Work that is already open: not filed, said here.
            if (!(error instanceof AlreadyThere)) throw error;
            alreadyThere.push(alreadyThereNote(draft.title, error));
            continue;
          }
          if (aiActor)
            await audit.insert("comment", {
              taskId: task.id,
              authorId: aiActor.id,
              kind: "comment",
              body: draft.evidence,
            });
          made.push({ num: task.num, title: task.title });
          if (project) linkedProjects.add(project.slug);
          const duplicate = duplicateNumber(draft.duplicateOf);
          if (duplicate !== undefined && openNumbers.has(duplicate))
            duplicates[task.num] = duplicate;
          const wsLanguage = await resolvedWorkspaceLanguage(db);
          await audit.flush(
            t(wsLanguage, "serverErrors.auditSourceDraftCreated", {
              num: task.num,
            }),
          );
        }
        if (ideaDrafts.length) {
          const existingIdeas = await db
            .select({ title: s.idea.title })
            .from(s.idea)
            .where(isNull(s.idea.archivedAt));
          const seenIdeaTitles = new Set(
            existingIdeas.map((i) => normalizeEvidence(i.title)),
          );
          const recipient =
            ctx.actor.kind === "agent" && ctx.actor.ownerId
              ? ctx.actor.ownerId
              : ctx.actor.id;
          let addedIdeas = 0;
          for (const draft of ideaDrafts) {
            if (addedIdeas >= 5) break;
            const key = normalizeEvidence(draft.title);
            if (seenIdeaTitles.has(key)) continue;
            seenIdeaTitles.add(key);
            const proposedIdea = await audit.insert("idea", {
              title: draft.title,
              summary: draft.summary ?? null,
              stage: "funke",
              draft: true,
              ownerId: recipient,
              creatorId: aiActor?.id ?? ctx.actor.id,
              sourceId: source.id,
              ...(home ? { projectId: home } : {}),
              sourceQuote: draft.evidence,
              updatedAt: now.toISOString(),
            });
            await notifyIdeaInbox(run, {
              kind: "idea_draft",
              actorId: recipient,
              ideaId: proposedIdea.id,
              ideaNum: proposedIdea.num,
              ideaTitle: proposedIdea.title,
              initiatorId: aiActor?.id,
            });
            await audit.flush(
              `Ideen-Vorschlag I-${proposedIdea.num} erstellt.`,
            );
            addedIdeas++;
          }
        }
        if (Object.keys(duplicates).length) meta.duplicates = duplicates;
        if (alreadyThere.length) meta.alreadyThere = alreadyThere;
        if (drafts.length > 7) {
          const sourceLanguage = await resolvedWorkspaceLanguage(db);
          meta.furtherMentions = t(
            sourceLanguage,
            "serverErrors.sourceFurtherMentions",
            {
              count: drafts.length - 7,
              titles: drafts
                .slice(7, 12)
                .map((draft) => draft.title.replace(/\s+/gu, " "))
                .join(", "),
            },
          );
        }

        const kind =
          source.kind === "transcript"
            ? "meeting"
            : source.kind === "mail" || source.kind === "slack"
              ? source.kind
              : "note";
        const recordedProjects = new Set<string>();
        let recorded = false;
        // An agent reading a Slack thread or upload only suggests timeline
        // entries; the person who asked adds them with a click.
        const suggestOnly =
          ctx.actor.kind === "agent" && !!metaString(source, "slackJobId");
        const timelineSuggestions: Record<string, unknown>[] = [];
        const timelineBase = {
          kind,
          actorId: ctx.actor.id,
          sourceId: source.id,
          at: source.occurredAt,
        } as const;
        for (const entry of result.timeline.slice(0, 5)) {
          const fallback =
            defaultProject ??
            (linkedProjects.size === 1
              ? projectBySlug.get([...linkedProjects][0])
              : undefined);
          const project =
            entry.project == null ? fallback : projectBySlug.get(entry.project);
          if (!hasEvidence(normalizedSource, entry.evidence)) continue;
          if (
            !validText(() => {
              checkText(run, "timelineTitle", entry.title, true);
              checkText(run, "timelineBody", entry.body, true);
            })
          )
            continue;
          if (suggestOnly) {
            // A timeline entry needs a project to be added with a click.
            if (project)
              timelineSuggestions.push({
                title: entry.title,
                ...(entry.body ? { body: entry.body } : {}),
                kind,
                ...(entry.level ? { level: entry.level } : {}),
                at: new Date(source.occurredAt).toISOString(),
                project: project.slug,
              });
            continue;
          }
          await audit.insert("timeline", {
            ...timelineBase,
            title: entry.title,
            body: entry.body,
            level: entry.level,
            projectId: project?.id,
          });
          recorded = true;
          if (project) recordedProjects.add(project.slug);
          const wsLanguage = await resolvedWorkspaceLanguage(db);
          await audit.flush(
            t(wsLanguage, "serverErrors.auditSourceTimelineCreated"),
          );
        }
        const suggestions = new Map<
          string,
          NonNullable<ExtractionResult["projectStatuses"]>[number]
        >();
        for (const suggestion of (result.projectStatuses ?? []).slice(0, 5)) {
          if (
            !projectBySlug.has(suggestion.project) ||
            !hasEvidence(normalizedSource, suggestion.evidence)
          )
            continue;
          suggestions.set(suggestion.project, suggestion);
          linkedProjects.add(suggestion.project);
        }
        if (suggestions.size)
          meta.projectStatusSuggestions = [...suggestions.values()];
        if (defaultProject) linkedProjects.add(defaultProject.slug);
        if (timelineSuggestions.length)
          meta.timelineSuggestions = timelineSuggestions;
        if (origin) {
          // The buttons commit with the drafts they belong to. A draft button
          // only ever approves a task that is still a draft.
          for (const [index, entry] of timelineSuggestions.entries())
            await db.insert(s.agentAction).values({
              sessionId: origin.sessionId,
              kind: "propose",
              actorId: origin.requesterId,
              op: "timeline.add",
              input: entry,
              label: describeOp("timeline.add", entry, "de"),
              meta: { source: source.id, marker: `timeline:${index}` },
            });
          for (const task of made)
            await db.insert(s.agentAction).values({
              sessionId: origin.sessionId,
              kind: "draft",
              op: "task.approve",
              input: { id: task.num },
              declineOp: "task.reject",
              declineInput: { id: task.num },
              label: `Z-${task.num} ${task.title}`,
              meta: {
                source: source.id,
                marker: `draft:${task.num}`,
                expect: { num: task.num, status: "draft" },
              },
            });
        }
        const fallbackTitle = Array.from(source.title).slice(0, 100).join("");
        for (const slug of suggestOnly ? [] : linkedProjects) {
          if (recordedProjects.has(slug)) continue;
          await audit.insert("timeline", {
            ...timelineBase,
            title: fallbackTitle,
            projectId: projectBySlug.get(slug)?.id,
          });
          recorded = true;
        }
        if (!recorded && !suggestOnly)
          await audit.insert("timeline", {
            ...timelineBase,
            title: fallbackTitle,
          });
        await audit.flush(
          t(
            await resolvedWorkspaceLanguage(db),
            "serverErrors.auditSourceInTimeline",
          ),
        );
      }
      // Whatever went wrong, somebody hears of it: the caller was told that
      // the source is being processed. Not what a person stopped themselves.
      if (result) await settleHandoff(run, current);
      else if (!stopped) {
        const handed = await handToAgent(run, current, error ?? "");
        if (handed) meta.handoffTask = handed;
      }
      await audit.update("source", current, {
        status: result ? "ready" : "failed",
        error: error ?? null,
        meta,
      });
      await audit.flush(
        t(
          await resolvedWorkspaceLanguage(db),
          result
            ? "serverErrors.auditSourceProcessed"
            : "serverErrors.auditSourceFailed",
        ),
      );
      return audit.events;
    });
    ctx.bus?.publish(events);
    startJobs(afterCommit, ctx);
  }

  try {
    const { projects, ...work } = await catalog(
      ctx.db,
      ctx.now,
      ctx.actor.id,
      source.projectId,
    );
    const extractor = ctx.extractor ?? createExtractor(ctx.db);
    const result = await extractBatches(extractor, {
      source,
      ...work,
      projects: projects.map(({ id: _id, ...project }) => project),
      project: projects.find((project) => project.id === source.projectId)
        ?.slug,
      uploader: ctx.actor.handle,
      recipientLanguage: await resolvedWorkspaceLanguage(ctx.db),
      meetingDate: metaString(source, "meetingDate"),
      instruction: metaString(source, "instruction"),
    });
    await finish(result);
  } catch (error) {
    await finish(
      undefined,
      error instanceof AiUnavailable
        ? error.message
        : t(
            await resolvedWorkspaceLanguage(ctx.db),
            "serverErrors.sourceAiFailed",
          ),
    );
  }
}

/** Queues a source for extraction after the caller's transaction commits. */
export function enqueue(ctx: RunContext, source: Source, actor = ctx.actor) {
  ctx.afterCommit.push((db) => processSource({ ...ctx, db, actor }, source));
}

export function processingMeta(ctx: OpContext) {
  return { processingAttempt: randomUUID(), processingStartedAt: stamp(ctx) };
}

const ingest = defineOp({
  name: "source.ingest",
  summary: "Extract draft tasks and timeline entries from source text.",
  kind: "write",
  positional: ["title"],
  input: z.strictObject({
    idempotencyKey: idempotencyKey.optional(),
    kind: z
      .enum(["transcript", "slack", "mail", "manual"])
      .describe("Source type."),
    title,
    text: z
      .string()
      .min(1)
      .max(2_000_000)
      .refine((text) => text.trim().length > 0, "Enter source text.")
      .describe("Transcript or thread text."),
    project: projectRef.optional(),
    occurredAt: datetime.optional(),
    instruction: z
      .string()
      .trim()
      .max(fieldLimits.sourceInstruction)
      .optional(),
    extract: z
      .enum(["server", "agent"])
      .optional()
      .describe("'agent': store only; an agent files it (doc.import)."),
    urgent: z
      .boolean()
      .optional()
      .describe("'agent' only: queue it for my chores agent."),
    // Not z.json(): its recursive $defs do not survive grouping into the
    // zack_source MCP tool, which then advertised an unresolvable $ref.
    meta: z.record(z.string(), z.unknown()).optional(),
  }),
  async handler(
    ctx,
    { project, occurredAt, instruction, extract, urgent, meta, ...input },
  ) {
    // Named at all, it asks for the chore instead of a task.
    const filing = urgent !== undefined;
    if (filing && extract !== "agent")
      validation("urgent needs extract 'agent'.");
    const person =
      ctx.actor.kind === "human" ? ctx.actor.id : ctx.actor.ownerId;
    if (filing && !person)
      validation("Only a person, or an agent of theirs, can queue filing.");
    const slackJobId =
      ctx.via === "slack" && typeof meta?.slackJobId === "string"
        ? meta.slackJobId
        : undefined;
    if (slackJobId) {
      const [existing] = await ctx.db
        .select({
          id: s.source.id,
          title: s.source.title,
          status: s.source.status,
        })
        .from(s.source)
        .where(
          and(
            eq(s.source.createdBy, ctx.actor.id),
            sql`${s.source.meta}->>'slackJobId' = ${slackJobId}`,
          ),
        )
        .limit(1);
      if (existing) return { ...existing, url: sourceUrl(ctx, existing.id) };
    }
    const projectId = project ? (await getProject(ctx, project)).id : null;
    const metadata = { ...meta };
    // Only a person's own agent, working in Slack, ties a source to their turn.
    const origin = agentOrigin(meta);
    if (
      !origin ||
      ctx.via !== "slack" ||
      ctx.actor.kind !== "agent" ||
      ctx.actor.ownerId !== origin.requesterId
    )
      delete metadata.agent;
    for (const key of [
      // Reserved: only a meeting's own pipeline links a source to it.
      "meetingId",
      "duplicates",
      "furtherMentions",
      "alreadyThere",
      "projectStatusSuggestions",
      "timelineSuggestions",
      "awaitingIntake",
      "handoffTask",
    ])
      delete metadata[key];
    const agentMode = extract === "agent";
    const source = await ctx.audit.insert("source", {
      ...input,
      projectId,
      status: agentMode ? "ready" : "processing",
      meta: {
        ...metadata,
        slackJobId,
        meetingDate: occurredAt,
        instruction,
        ...(filing
          ? {}
          : agentMode
            ? { awaitingIntake: true }
            : processingMeta(ctx)),
      },
      occurredAt: occurredAt ?? stamp(ctx),
      createdBy: ctx.actor.id,
    });
    const stored = {
      id: source.id,
      title: source.title,
      status: source.status,
      url: sourceUrl(ctx, source.id),
    };
    if (filing && person) {
      await queueFiling(ctx, source, person, urgent);
      return {
        ...stored,
        queued: urgent ? ("urgent" as const) : ("normal" as const),
        next: "Queued for the person's chores agent, which files it into the wiki. Nothing more to do.",
      };
    }
    // An agent that stores notes itself files them now; a task to do so would
    // only be claimed and closed again.
    if (agentMode && ctx.actor.kind === "agent")
      return {
        ...stored,
        next: (await isAreaOn(ctx.db, "wiki"))
          ? `File what it says now, citing source ${source.id}: doc.import with sourceId, or doc.remember. No task for this.`
          : "File what it says now: the meeting with timeline.add, commitments as tasks. No task for this.",
      };
    if (agentMode) {
      // One small task to file it: for the person's agent, without one for them.
      const doer = await whoPicksUp(ctx, ctx.actor.id);
      const wsLanguage = await resolvedWorkspaceLanguage(ctx.db);
      const instruction = t(wsLanguage, "serverErrors.sourceIntakeBody", {
        id: source.id,
      });
      const task = await createTask(ctx, {
        title: t(wsLanguage, "serverErrors.sourceIntakeTitle", {
          title: input.title,
        }).slice(0, 100),
        body: doer?.agent
          ? instruction
          : `${t(wsLanguage, "sourceHandoff.forPerson")}\n\n${instruction}`,
        project,
        assignee: doer?.handle ?? null,
        weight: "easy",
        tags: ["meeting-intake"],
        confirmed: true,
      });
      return { ...stored, intakeTask: task.num };
    }
    enqueue(ctx, source);
    return stored;
  },
});
const voice = defineOp({
  name: "source.voice",
  summary: "Create a task from an uploaded voice memo.",
  kind: "write",
  positional: ["fileId"],
  input: z.strictObject({
    ...taskPlacement,
    ...taskAssignment,
    fileId: recordId.describe("ID of your uploaded audio file."),
    title: title.optional(),
    body: body.optional(),
  }),
  async handler(ctx, { fileId, title, ...input }) {
    const [file] = await ctx.db
      .select({
        mime: s.file.mime,
        name: s.file.name,
        size: s.file.size,
        createdBy: s.file.createdBy,
      })
      .from(s.file)
      .where(and(eq(s.file.id, fileId), isNull(s.file.deletedAt)));
    const audio = found(file, "Datei");
    if (audio.createdBy !== ctx.actor.id)
      forbidden(
        "Du kannst nur eine eigene Audiodatei als Sprachnotiz verwenden.",
      );
    if (audio.size > maxVoiceSize) validation(tooLargeText(maxVoiceSize));
    if (!audio.size || !audioFormat(audio))
      validation(
        "Wähle eine Audiodatei im Format WebM, MP4, M4A, MP3, WAV, Ogg oder FLAC.",
      );
    const [existing] = await ctx.db
      .select({ task: s.task })
      .from(s.source)
      .innerJoin(s.task, eq(s.task.sourceId, s.source.id))
      .where(eq(s.source.voiceFileId, fileId));
    if (existing) return existing.task;
    const project = input.project ? await getProject(ctx, input.project) : null;
    const wsLanguage = await resolvedWorkspaceLanguage(ctx.db);
    const date = formatDate(wsLanguage, ctx.now, {
      dateStyle: "medium",
      timeZone: ctx.tz ?? process.env.ZACK_TZ ?? "Europe/Berlin",
    });
    const memoTitle = t(wsLanguage, "serverErrors.voiceMemoTitle", {
      date,
    });
    const configured = !!transcriberFor(ctx);
    const source = await ctx.audit.insert("source", {
      kind: "voice",
      title: memoTitle,
      text: "",
      voiceFileId: fileId,
      projectId: project?.id,
      status: configured ? "processing" : "untranscribed",
      meta: {
        generateTitle: title === undefined,
        generateBody: input.body === undefined,
        ...(configured ? processingMeta(ctx) : {}),
      },
      occurredAt: stamp(ctx),
      createdBy: ctx.actor.id,
    });
    const task = await createTask(
      ctx,
      { ...input, title: title ?? memoTitle },
      { id: source.id, draft: false },
    );
    if (configured) enqueue(ctx, source);
    return task;
  },
});
async function pauseMeeting(ctx: OpContext, source: Source, attempt?: string) {
  await writeTransaction(ctx.db, async (db) => {
    const [current] = await db
      .select()
      .from(s.source)
      .where(eq(s.source.id, source.id))
      .for("update");
    if (
      current?.status !== "processing" ||
      metaString(current, "processingAttempt") !== attempt
    )
      return;
    const meta = { ...current.meta };
    delete meta.processingAttempt;
    delete meta.processingStartedAt;
    await db
      .update(s.source)
      .set({ status: "held", meta })
      .where(eq(s.source.id, current.id));
    await db
      .update(s.meeting)
      .set({ state: "waiting" })
      .where(
        and(
          eq(s.meeting.sourceId, current.id),
          eq(s.meeting.state, "processing"),
        ),
      );
  });
}

const retry = defineOp({
  name: "source.retry",
  summary: "Retry a failed source extraction.",
  kind: "write",
  positional: ["id"],
  input: z.strictObject({ id: recordId.describe("Source ID.") }),
  async handler(ctx, { id }) {
    const [row] = await ctx.db
      .select()
      .from(s.source)
      .where(
        and(
          eq(s.source.id, id),
          sourceVisible(ctx.actor.ownerId ?? ctx.actor.id),
        ),
      );
    const previous = found(row, "Quelle");
    // A meeting's source restarts through the meeting, under its rules.
    const meeting = await loadMeeting(ctx.db, previous);
    if (meeting) {
      if (meeting.state !== "agent" || meeting.meta.deletedAt)
        conflict("Dieses Meeting wartet nicht auf eine neue Auswertung.");
      await startMeeting(ctx, meeting);
      return { id: previous.id, title: previous.title, status: "processing" };
    }
    if (previous.createdBy !== ctx.actor.id && ctx.actor.role !== "owner")
      forbidden(
        "Nur der Uploader oder der Workspace-Inhaber kann die Auswertung erneut starten.",
      );
    if (previous.status !== "failed" && previous.status !== "untranscribed")
      conflict(
        "Nur fehlgeschlagene Auswertungen können erneut gestartet werden.",
      );
    if (previous.kind === "voice" && !previous.text && !transcriberFor(ctx))
      conflict(transcriptionUnavailable);
    const [uploader] = await ctx.db
      .select()
      .from(s.actor)
      .where(eq(s.actor.id, previous.createdBy));
    const { voiceFailure: _voiceFailure, ...meta } = previous.meta ?? {};
    const source = await ctx.audit.update("source", previous, {
      status: "processing",
      error: null,
      meta: {
        ...meta,
        ...processingMeta(ctx),
      },
    });
    enqueue(ctx, source, uploader);
    return { id: source.id, title: source.title, status: source.status };
  },
});

export async function resumeSources(
  ctx: Pick<OpContext, "db" | "bus" | "extractor" | "transcriber">,
) {
  await resumeWiki(ctx.db);
  await resumeFiling(ctx.db, ctx.bus);
  await logEarlier(ctx.db);
  const cutoff = new Date(Date.now() - 60_000).toISOString();
  const sources = await ctx.db
    .select({ source: s.source, actor: s.actor })
    .from(s.source)
    .innerJoin(s.actor, eq(s.actor.id, s.source.createdBy))
    .where(
      and(
        eq(s.source.status, "processing"),
        sql`coalesce(${s.source.meta}->>'processingStartedAt', ${s.source.createdAt}::text)::timestamptz < ${cutoff}::timestamptz`,
      ),
    );
  for (const { source, actor } of sources)
    await processSource(
      { ...ctx, actor, via: "system", now: new Date() },
      source,
    );
}

const draftCounts = {
  total: count(s.task.id),
  pending:
    sql<number>`count(${s.task.id}) filter (where ${s.task.status} = 'draft')`.mapWith(
      Number,
    ),
};
const sourceTasks = eq(s.task.sourceId, s.source.id);

const listedStatuses = s.sourceStatus.enumValues.filter(
  (status) => status !== "held",
) as [Status, ...Status[]];
type Status = (typeof s.sourceStatus.enumValues)[number];

function withVoiceDiagnostic<T extends Parameters<typeof voiceFailureFor>[0]>(
  row: T,
) {
  const voiceFailure = voiceFailureFor(row);
  return {
    ...row,
    voiceFailure,
    error: voiceFailure ? voiceFailureText(voiceFailure, "en") : row.error,
  };
}

const list = defineOp({
  name: "source.list",
  summary: "List previously ingested sources.",
  kind: "read",
  input: z.strictObject({
    project: projectRef.optional(),
    // "processing" also finds a meeting's source held for a later document.
    status: z.enum(listedStatuses).optional().describe("Processing status."),
    saved: z
      .boolean()
      .optional()
      .describe("Saved chats only: waiting ones first, urgent on top."),
    offset,
    limit,
  }),
  async handler(ctx, { project, status, saved, offset = 0, limit = 100 }) {
    const parent = project ? await getProject(ctx, project) : undefined;
    const visible = and(
      parent ? eq(s.source.projectId, parent.id) : undefined,
      sourceVisible(ctx.actor.ownerId ?? ctx.actor.id),
    );
    const chats = saved ? await savedChats(ctx.db) : undefined;
    let page: string[] | undefined;
    if (chats) {
      const open = await ctx.db
        .select({ id: s.source.id })
        .from(s.source)
        .where(
          and(
            visible,
            sql`${s.source.id} = any(${`{${[...chats.keys()].join(",")}}`}::uuid[])`,
          ),
        );
      const ids = new Set(open.map(({ id }) => id));
      page = [...chats.keys()]
        .filter((id) => ids.has(id))
        .slice(offset, offset + limit);
    }
    const rows = await ctx.db
      .select({
        id: s.source.id,
        kind: s.source.kind,
        title: s.source.title,
        project: s.project.slug,
        occurredAt: s.source.occurredAt,
        status: s.source.status,
        error: s.source.error,
        meta: s.source.meta,
        drafts: draftCounts,
      })
      .from(s.source)
      .leftJoin(s.project, eq(s.project.id, s.source.projectId))
      .leftJoin(s.task, sourceTasks)
      .where(
        and(
          page && inArray(s.source.id, page),
          status === "processing"
            ? inArray(s.source.status, ["processing", "held"])
            : status
              ? eq(s.source.status, status)
              : undefined,
          visible,
        ),
      )
      .groupBy(s.source.id, s.project.slug)
      .orderBy(desc(s.source.occurredAt))
      .offset(page ? 0 : offset)
      .limit(limit);
    if (page) {
      const place = new Map(page.map((id, i) => [id, i]));
      rows.sort((a, b) => (place.get(a.id) ?? 0) - (place.get(b.id) ?? 0));
    }
    return rows.map((row) => {
      const { meta: _meta, ...item } = withVoiceDiagnostic(row);
      return { ...item, saved: chats?.get(row.id) ?? null };
    });
  },
});
const get = defineOp({
  name: "source.get",
  summary: "Read a source and its processing status.",
  kind: "read",
  positional: ["id"],
  input: z.strictObject({
    id: recordId.describe("Source ID."),
    text: z.boolean().optional().describe("Include source text."),
  }),
  async handler(ctx, { id, text }) {
    const { text: _text, ...metadata } = getTableColumns(s.source);
    const [row] = await ctx.db
      .select({
        ...metadata,
        ...(text ? { text: s.source.text } : {}),
        drafts: draftCounts,
      })
      .from(s.source)
      .leftJoin(s.task, sourceTasks)
      .where(
        and(
          eq(s.source.id, id),
          sourceVisible(ctx.actor.ownerId ?? ctx.actor.id),
        ),
      )
      .groupBy(s.source.id);
    const source = withVoiceDiagnostic(found(row, "Source"));
    return {
      ...source,
      url: sourceUrl(ctx, id),
      saved: (await savedChats(ctx.db, [id])).get(id) ?? null,
      pages: await pagesFrom(ctx, id),
    };
  },
});
/**
 * Dictation for any text field: the words of a recording you just uploaded,
 * nothing created. The recording is removed afterwards; only the text stays,
 * wherever the caller puts it.
 */
const transcribe = defineOp({
  name: "source.transcribe",
  summary:
    "Turn your own uploaded audio file into text, for dictating into a field. Creates nothing and removes the file.",
  kind: "write",
  // A web field helper; an agent already has the words it would dictate.
  mcp: "code-only",
  positional: ["fileId"],
  input: z.strictObject({
    fileId: recordId.describe("ID of your uploaded audio file."),
  }),
  async handler(ctx, { fileId }) {
    const provider = transcriberFor(ctx);
    if (!provider)
      validation(
        "Transcription is not configured on this server.",
        "Ask the owner to set a transcription key (Mistral, OpenAI or Cloudflare).",
      );
    // The bytes come last: a file refused here may have 50 MB.
    const { data, ...facts } = getTableColumns(s.file);
    const [file] = await ctx.db
      .select(facts)
      .from(s.file)
      .where(and(eq(s.file.id, fileId), isNull(s.file.deletedAt)));
    const audio = found(file, "File");
    if (audio.createdBy !== ctx.actor.id)
      forbidden("Only your own recording can be transcribed.");
    if (audio.size > maxVoiceSize) validation(tooLargeText(maxVoiceSize));
    if (!audio.size || !audioFormat(audio))
      validation(
        "Choose an audio file in WebM, MP4, M4A, MP3, WAV, Ogg or FLAC format.",
      );
    const [bytes] = await ctx.db
      .select({ data })
      .from(s.file)
      .where(eq(s.file.id, fileId));
    const speaker = await speakerLanguage(ctx, ctx.actor.id);
    let text: string;
    try {
      text = (
        await provider.transcribe(
          { ...audio, ...found(bytes, "File") },
          speaker,
        )
      ).trim();
    } catch {
      throw new OpError("internal", "Transcription failed. Try again.");
    }
    await ctx.db
      .update(s.file)
      .set({ deletedAt: stamp(ctx) })
      .where(eq(s.file.id, fileId));
    return { text };
  },
});

export const sourceOps = [ingest, voice, transcribe, list, get, retry] as const;

export function startJobs(
  jobs: ((db: Db) => Promise<void>)[],
  ctx: Pick<OpContext, "db" | "background">,
) {
  for (const job of jobs) {
    const pending = new Promise<void>((resolve) => setTimeout(resolve, 0)).then(
      () => job(ctx.db),
    );
    if (ctx.background) ctx.background(pending);
    else void pending.catch(() => console.error("Zack background job failed."));
  }
}
