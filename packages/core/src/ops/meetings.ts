import { and, desc, eq, gte, inArray, isNull, lte, or, sql } from "drizzle-orm";
import { z } from "zod";
import { normalizeEvidence } from "../ai/batches.ts";
import {
  aiUnavailable,
  meetingCost,
  spendByJob,
  spentThisMonth,
  workspaceSettings,
} from "../ai/budget.ts";
import { extractionResultSchema } from "../ai/index.ts";
import * as s from "../db/schema.ts";
import { conflict, forbidden, found, validation } from "../errors.ts";
import { startMeeting } from "../meetings/arrive.ts";
import { buildBriefing } from "../meetings/briefing.ts";
import { seal } from "../meetings/credentials.ts";
import {
  googleApi,
  googleProblem,
  serviceAccountKey,
} from "../meetings/google.ts";
import { meetingHealth } from "../meetings/health.ts";
import {
  applyResult,
  meetingTasks,
  previousMeeting,
} from "../meetings/process.ts";
import { syncGoogle } from "../meetings/sync-google.ts";
import { scrubHistory } from "../meetings/tick.ts";
import {
  canSeeMeeting,
  liveMeeting,
  meetingVisible,
} from "../meetings/visibility.ts";
import { defineOp, type RunContext } from "./define.ts";
import {
  actorRef,
  date,
  getActor,
  getProject,
  human,
  limit,
  owner,
  projectRef,
  recordId,
  stamp,
  taskNo,
} from "./fields.ts";
import { transition } from "./tasks.ts";

const provider = z
  .enum(s.meetingProvider.enumValues)
  .describe("google or slack.");
const rule = z
  .enum(s.meetingRule.enumValues)
  .describe("process, ask (the participants decide) or skip.");
type Meeting = typeof s.meeting.$inferSelect;

async function visibleMeeting(ctx: RunContext, id: string) {
  const [row] = await ctx.db
    .select()
    .from(s.meeting)
    .where(and(eq(s.meeting.id, id), liveMeeting));
  const meeting = found(row, "Meeting");
  if (!canSeeMeeting(ctx.actor.ownerId ?? ctx.actor.id, meeting))
    found(undefined, "Meeting");
  return meeting;
}
/** People act for themselves; an agent acts for the human who owns it. */
const viewer = (ctx: RunContext) => ctx.actor.ownerId ?? ctx.actor.id;

function participantOrOwner(ctx: RunContext, meeting: Meeting) {
  if (ctx.actor.role === "owner" && ctx.actor.kind === "human") return;
  if (!meeting.participants.some((person) => person.actorId === ctx.actor.id))
    forbidden("Only participants or the workspace owner can do this.");
}

const status = defineOp({
  name: "meeting.status",
  summary:
    "Show connected meeting platforms, the last arrival, problems, rules and the model budget.",
  kind: "read",
  input: z.strictObject({}),
  async handler(ctx) {
    const settings = await workspaceSettings(ctx.db);
    const connections = await ctx.db
      .select({
        provider: s.meetingConnection.provider,
        enabled: s.meetingConnection.enabled,
        config: s.meetingConnection.config,
        problem: s.meetingConnection.problem,
        checkedAt: s.meetingConnection.checkedAt,
        createdAt: s.meetingConnection.createdAt,
      })
      .from(s.meetingConnection);
    const health = new Map<string, string | null>();
    for (const row of connections)
      if (row.enabled)
        health.set(
          row.provider,
          await meetingHealth(
            ctx.db,
            row.provider,
            String(row.config.connectedAt ?? row.createdAt),
            ctx.now,
          ),
        );
    const last = await ctx.db
      .select({
        provider: s.meeting.provider,
        at: sql<string | null>`max(${s.meeting.arrivedAt})`,
        count: sql<number>`count(*)`.mapWith(Number),
      })
      .from(s.meeting)
      .where(liveMeeting)
      .groupBy(s.meeting.provider);
    const spent = await spentThisMonth(ctx.db, ctx.now);
    const perMeeting = await meetingCost(ctx.db, ctx.now);
    const unavailable = await aiUnavailable(
      ctx.db,
      ctx.now,
      process.env,
      !!ctx.extractor,
    );
    const waitingForAgent = await ctx.db
      .select({ count: sql<number>`count(*)`.mapWith(Number) })
      .from(s.meeting)
      .where(and(eq(s.meeting.state, "agent"), liveMeeting));
    return {
      platforms: s.meetingProvider.enumValues.map((name) => {
        const connection = connections.find((row) => row.provider === name);
        const arrival = last.find((row) => row.provider === name);
        return {
          provider: name,
          connected: !!connection?.enabled,
          account:
            name === "google"
              ? ((connection?.config.admin as string | undefined) ?? null)
              : null,
          problem: connection?.enabled
            ? (connection.problem ?? health.get(name) ?? null)
            : name === "slack" && !process.env.SLACK_BOT_TOKEN
              ? "Slack ist auf diesem Server nicht eingerichtet."
              : null,
          checkedAt: connection?.checkedAt ?? null,
          lastMeetingAt: arrival?.at ?? null,
          meetings: arrival?.count ?? 0,
        };
      }),
      model: {
        problem: unavailable ?? null,
        budgetCents: settings.aiBudgetCents,
        spentCents: Math.ceil(spent / 10_000),
        byJob: await spendByJob(ctx.db, ctx.now),
        centsPerMeeting:
          perMeeting?.meetings && perMeeting.micros
            ? Math.round(perMeeting.micros / perMeeting.meetings / 100) / 100
            : null,
        waitingForAgent: waitingForAgent[0]?.count ?? 0,
      },
      settings: {
        meetingTasks: settings.meetingTasks,
        externalRule: settings.externalRule,
        privateRule: settings.privateRule,
        transcriptDays: settings.transcriptDays,
        briefingMinutes: settings.briefingMinutes,
        aiBudgetDollars: settings.aiBudgetCents / 100,
      },
    };
  },
});

const connect = defineOp({
  name: "meeting.connect",
  summary:
    "Connect Google Workspace (service-account key with domain-wide delegation) or Slack huddles. Owner only.",
  kind: "write",
  positional: ["provider"],
  input: z.strictObject({
    provider,
    serviceAccountKey: z
      .string()
      .max(20_000)
      .optional()
      .describe("Google only: the JSON key file's full text."),
    admin: z
      .email()
      .optional()
      .describe(
        "Google only: a Workspace admin's email, used to list members.",
      ),
  }),
  async handler(ctx, input) {
    owner(ctx);
    const [existing] = await ctx.db
      .select()
      .from(s.meetingConnection)
      .where(eq(s.meetingConnection.provider, input.provider));
    let values: Partial<typeof s.meetingConnection.$inferInsert>;
    if (input.provider === "google") {
      if (!input.serviceAccountKey || !input.admin)
        validation(
          "Google braucht die Schlüsseldatei und die E-Mail eines Workspace-Admins.",
          "Pass serviceAccountKey (the JSON text) and admin.",
        );
      let key: z.infer<typeof serviceAccountKey>;
      try {
        key = serviceAccountKey.parse(JSON.parse(input.serviceAccountKey));
      } catch {
        validation(
          "Das ist keine Schlüsseldatei eines Dienstkontos (JSON mit type service_account).",
          "Create a JSON key for the service account (setup step 3) and paste its full text.",
        );
      }
      // Proves delegation before anything is stored.
      let members = 0;
      try {
        members = (await googleApi(key, input.admin).users()).length;
      } catch (error) {
        validation(googleProblem(error));
      }
      values = {
        enabled: true,
        config: {
          admin: input.admin.toLowerCase(),
          clientId: key.client_id,
          members,
          connectedAt: stamp(ctx),
        },
        secret: seal(JSON.stringify(key)),
        problem: null,
        checkedAt: stamp(ctx),
      };
    } else {
      if (!process.env.SLACK_BOT_TOKEN || !process.env.SLACK_SIGNING_SECRET)
        validation(
          "Slack ist auf diesem Server nicht eingerichtet: SLACK_BOT_TOKEN und SLACK_SIGNING_SECRET setzen.",
          "Follow docs/integrations/slack.md, then connect again.",
        );
      values = {
        enabled: true,
        config: { connectedAt: stamp(ctx) },
        problem: null,
      };
    }
    const row = existing
      ? await ctx.audit.update("meeting_connection", existing, values)
      : await ctx.audit.insert("meeting_connection", {
          provider: input.provider,
          config: {},
          createdBy: ctx.actor.id,
          ...values,
        });
    if (input.provider === "google")
      ctx.afterCommit.push((db) =>
        syncGoogle({ ...ctx, db, now: new Date() }).then(() => undefined),
      );
    return {
      provider: row.provider,
      connected: row.enabled,
      config: row.config,
    };
  },
});

const disconnect = defineOp({
  name: "meeting.disconnect",
  summary:
    "Stop reading meetings from a platform and delete its stored credential. Meetings already in Zack stay. Owner only.",
  kind: "write",
  positional: ["provider"],
  input: z.strictObject({ provider }),
  async handler(ctx, { provider }) {
    owner(ctx);
    const [existing] = await ctx.db
      .select()
      .from(s.meetingConnection)
      .where(eq(s.meetingConnection.provider, provider));
    if (!existing) return { provider, connected: false };
    await ctx.audit.update("meeting_connection", existing, {
      enabled: false,
      secret: null,
      problem: null,
    });
    return { provider, connected: false };
  },
});

const settingsOp = defineOp({
  name: "meeting.settings",
  summary:
    "Change meeting rules and the monthly model budget for background jobs. Owner only.",
  kind: "write",
  input: z.strictObject({
    meetingTasks: z
      .enum(["zusagen", "entwurf"])
      .optional()
      .describe(
        "zusagen: a task someone took on themselves in the meeting is created at once, the rest are drafts. entwurf: every task is a draft.",
      ),
    externalRule: rule.optional().describe("Meetings with external guests."),
    privateRule: rule.optional().describe("Calendar events marked private."),
    transcriptDays: z
      .number()
      .int()
      .min(1)
      .max(3650)
      .optional()
      .describe("Days raw transcripts are kept."),
    briefingMinutes: z
      .number()
      .int()
      .min(0)
      .max(120)
      .optional()
      .describe("Minutes before a meeting for the briefing; 0 turns it off."),
    aiBudgetDollars: z
      .number()
      .min(0)
      .max(100_000)
      .optional()
      .describe("Monthly model budget for background jobs in US dollars."),
  }),
  async handler(ctx, { aiBudgetDollars, ...input }) {
    owner(ctx);
    const current = await workspaceSettings(ctx.db);
    const next = await ctx.audit.update("workspace_setting", current, {
      ...input,
      ...(aiBudgetDollars === undefined
        ? {}
        : { aiBudgetCents: Math.round(aiBudgetDollars * 100) }),
    });
    const { id: _id, createdAt: _createdAt, aiBudgetCents, ...rest } = next;
    return { ...rest, aiBudgetDollars: aiBudgetCents / 100 };
  },
});

const sync = defineOp({
  name: "meeting.sync",
  summary:
    "Read new Google meetings now instead of within two minutes. Owner only.",
  kind: "write",
  input: z.strictObject({}),
  async handler(ctx) {
    owner(ctx);
    ctx.afterCommit.push((db) =>
      syncGoogle({ ...ctx, db, now: new Date() }).then(() => undefined),
    );
    return { started: true };
  },
});

function people(meeting: Meeting) {
  return meeting.participants.map((person) => ({
    name: person.name,
    ...(person.external ? { external: true } : {}),
  }));
}

const list = defineOp({
  name: "meeting.list",
  summary:
    "List meetings, newest first, filtered by project, participant or date.",
  kind: "read",
  input: z.strictObject({
    project: projectRef.optional(),
    participant: actorRef.optional().describe("Handle of a participant."),
    from: date.optional(),
    to: date.optional(),
    limit,
  }),
  async handler(ctx, input) {
    const project = input.project
      ? await getProject(ctx, input.project)
      : undefined;
    const person = input.participant
      ? await getActor(ctx, input.participant, false)
      : undefined;
    const rows = await ctx.db
      .select({ meeting: s.meeting, project: s.project.slug })
      .from(s.meeting)
      .leftJoin(s.project, eq(s.project.id, s.meeting.projectId))
      .where(
        and(
          liveMeeting,
          meetingVisible(viewer(ctx)),
          project ? eq(s.meeting.projectId, project.id) : undefined,
          person
            ? sql`${s.meeting.participants} @> ${JSON.stringify([{ actorId: person.id }])}::jsonb`
            : undefined,
          input.from ? gte(s.meeting.startedAt, input.from) : undefined,
          input.to
            ? lte(s.meeting.startedAt, `${input.to}T23:59:59.999Z`)
            : undefined,
        ),
      )
      .orderBy(desc(s.meeting.startedAt))
      .limit(input.limit ?? 30);
    return rows.map(({ meeting, project }) => ({
      id: meeting.id,
      title: meeting.title,
      provider: meeting.provider,
      startedAt: meeting.startedAt,
      state: meeting.state,
      project,
      people: people(meeting).map((person) => person.name),
      decisions: meeting.summary?.decisions ?? [],
    }));
  },
});

const get = defineOp({
  name: "meeting.get",
  summary:
    "Read one meeting as its card: summary, proposed tasks, follow-ups from the last meeting of the series.",
  kind: "read",
  positional: ["id"],
  input: z.strictObject({
    id: recordId.describe("Meeting ID."),
    text: z
      .boolean()
      .optional()
      .describe("Include the transcript and notes text."),
  }),
  async handler(ctx, { id, text }) {
    const meeting = await visibleMeeting(ctx, id);
    const [project] = meeting.projectId
      ? await ctx.db
          .select({ slug: s.project.slug, name: s.project.name })
          .from(s.project)
          .where(eq(s.project.id, meeting.projectId))
      : [];
    const tasks = await meetingTasks(ctx.db, meeting);
    const previous = await previousMeeting(ctx.db, meeting);
    const followUps = previous ? await meetingTasks(ctx.db, previous) : [];
    const [series] = meeting.seriesId
      ? await ctx.db
          .select()
          .from(s.meetingSeries)
          .where(eq(s.meetingSeries.id, meeting.seriesId))
      : [];
    const [source] =
      text && meeting.sourceId
        ? await ctx.db
            .select({ text: s.source.text, meta: s.source.meta })
            .from(s.source)
            .where(eq(s.source.id, meeting.sourceId))
        : [];
    const touched = Array.isArray(meeting.meta.touched)
      ? (meeting.meta.touched as string[])
      : [];
    const mentioned = touched.length
      ? await ctx.db
          .select({
            num: s.task.num,
            title: s.task.title,
            status: s.task.status,
          })
          .from(s.task)
          .where(inArray(s.task.id, touched))
      : [];
    return {
      id: meeting.id,
      title: meeting.title,
      provider: meeting.provider,
      startedAt: meeting.startedAt,
      endedAt: meeting.endedAt,
      state: meeting.state,
      restricted: meeting.restricted,
      external: meeting.external,
      project: project ?? null,
      filed: meeting.meta.filedBy
        ? "person"
        : series?.projectId && series.projectId === meeting.projectId
          ? "series"
          : meeting.projectId
            ? "inferred"
            : null,
      people: people(meeting),
      summary: meeting.summary ?? { decisions: [], open: [] },
      tasks: tasks.map(({ id: _id, assigneeId: _a, ...task }) => task),
      mentioned,
      followUps: previous
        ? {
            meeting: {
              id: previous.id,
              title: previous.title,
              startedAt: previous.startedAt,
            },
            tasks: followUps
              .filter((task) => task.status !== "draft")
              .map(({ num, title, status, assignee }) => ({
                num,
                title,
                assignee,
                done: status === "done",
              })),
          }
        : null,
      sourceId: meeting.sourceId,
      ...(meeting.state === "agent"
        ? {
            agent: {
              task: meeting.meta.agentTask ?? null,
              reason: meeting.meta.agentReason ?? null,
            },
          }
        : {}),
      ...(source
        ? { text: source.text, textPurged: !!source.meta?.textPurgedAt }
        : {}),
    };
  },
});

function passages(text: string, words: string[], max = 3) {
  const lines = text.split("\n").filter((line) => line.trim());
  const scored = lines
    .map((line, index) => ({
      index,
      score: words.filter((word) => line.toLowerCase().includes(word)).length,
    }))
    .filter((line) => line.score > 0)
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .slice(0, max)
    .sort((a, b) => a.index - b.index);
  return scored.map(({ index }) =>
    Array.from(lines[index].trim()).slice(0, 300).join(""),
  );
}

const search = defineOp({
  name: "meeting.search",
  summary:
    'Answer "what did we discuss with X about Y": matching passages with the meeting they come from.',
  kind: "read",
  positional: ["query"],
  input: z.strictObject({
    query: z
      .string()
      .trim()
      .max(200)
      .optional()
      .describe("Words to find in transcripts, notes and summaries."),
    participant: actorRef.optional().describe("Handle of a participant."),
    person: z
      .string()
      .trim()
      .max(120)
      .optional()
      .describe(
        "Name of a participant who is not in Zack, such as a customer.",
      ),
    project: projectRef.optional(),
    from: date.optional(),
    to: date.optional(),
    limit: z
      .number()
      .int()
      .min(1)
      .max(20)
      .optional()
      .describe("Meetings (default 5)."),
  }),
  async handler(ctx, input) {
    const words = (input.query ?? "")
      .toLowerCase()
      .split(/[^\p{L}\p{N}-]+/u)
      .filter((word) => word.length >= 3)
      .slice(0, 8);
    const project = input.project
      ? await getProject(ctx, input.project)
      : undefined;
    const actor = input.participant
      ? await getActor(ctx, input.participant, false)
      : undefined;
    const rows = await ctx.db
      .select({
        meeting: s.meeting,
        project: s.project.slug,
        text: s.source.text,
      })
      .from(s.meeting)
      .leftJoin(s.source, eq(s.source.id, s.meeting.sourceId))
      .leftJoin(s.project, eq(s.project.id, s.meeting.projectId))
      .where(
        and(
          liveMeeting,
          eq(s.meeting.state, "ready"),
          meetingVisible(viewer(ctx)),
          project ? eq(s.meeting.projectId, project.id) : undefined,
          actor
            ? sql`${s.meeting.participants} @> ${JSON.stringify([{ actorId: actor.id }])}::jsonb`
            : undefined,
          input.person
            ? sql`exists (select 1 from jsonb_array_elements(${s.meeting.participants}) p where lower(p->>'name') like ${`%${input.person.toLowerCase().replace(/[\\%_]/g, "\\$&")}%`})`
            : undefined,
          input.from ? gte(s.meeting.startedAt, input.from) : undefined,
          input.to
            ? lte(s.meeting.startedAt, `${input.to}T23:59:59.999Z`)
            : undefined,
          ...words.map((word) => {
            const pattern = `%${word.replace(/[\\%_]/g, "\\$&")}%`;
            return or(
              sql`lower(${s.source.text}) like ${pattern}`,
              sql`lower(${s.meeting.title}) like ${pattern}`,
              sql`lower(${s.meeting.summary}::text) like ${pattern}`,
            );
          }),
        ),
      )
      .orderBy(desc(s.meeting.startedAt))
      .limit(input.limit ?? 5);
    return rows.map(({ meeting, project, text }) => {
      const summary = [
        ...(meeting.summary?.decisions ?? []).map(
          (line) => `Entscheidung: ${line}`,
        ),
        ...(meeting.summary?.open ?? []).map((line) => `Offen: ${line}`),
      ];
      return {
        id: meeting.id,
        title: meeting.title,
        startedAt: meeting.startedAt,
        project,
        people: people(meeting).map((person) => person.name),
        passages: words.length
          ? passages(`${summary.join("\n")}\n${text ?? ""}`, words)
          : summary.slice(0, 3),
      };
    });
  },
});

const accept = defineOp({
  name: "meeting.accept",
  summary:
    "Accept the proposed tasks of a meeting in one step: your drafts and the unassigned ones, or only the listed numbers.",
  kind: "write",
  positional: ["id"],
  input: z.strictObject({
    id: recordId.describe("Meeting ID."),
    tasks: z
      .array(
        z.union([
          z.number().int().positive(),
          z.string().regex(/^(?:Z-)?\d{1,10}$/i),
        ]),
      )
      .max(20)
      .optional()
      .describe("Only these task numbers."),
  }),
  async handler(ctx, { id, tasks: only }) {
    human(ctx);
    const meeting = await visibleMeeting(ctx, id);
    const wanted = only
      ? new Set(only.map((value) => taskNo(value)))
      : undefined;
    const drafts = meeting.sourceId
      ? await ctx.db
          .select()
          .from(s.task)
          .where(
            and(
              eq(s.task.sourceId, meeting.sourceId),
              eq(s.task.status, "draft"),
              wanted
                ? inArray(s.task.num, [...wanted])
                : or(
                    eq(s.task.assigneeId, ctx.actor.id),
                    isNull(s.task.assigneeId),
                  ),
            ),
          )
          .orderBy(s.task.num)
      : [];
    const approved: number[] = [];
    for (const task of drafts) {
      await transition(ctx, task, "todo", { action: "approve" });
      approved.push(task.num);
    }
    const items = await ctx.db
      .select()
      .from(s.inboxItem)
      .where(
        and(
          eq(s.inboxItem.meetingId, meeting.id),
          eq(s.inboxItem.actorId, ctx.actor.id),
          isNull(s.inboxItem.clearedAt),
        ),
      );
    for (const item of items)
      await ctx.audit.update("inbox_item", item, {
        clearedAt: stamp(ctx),
        action: "accepted",
      });
    return { approved };
  },
});

const file = defineOp({
  name: "meeting.file",
  summary:
    "File a meeting under a project (or none). Zack remembers it for the meeting's series.",
  kind: "write",
  positional: ["id", "project"],
  input: z.strictObject({
    id: recordId.describe("Meeting ID."),
    project: projectRef.nullable().describe("Project slug, or null for none."),
  }),
  async handler(ctx, input) {
    human(ctx);
    const meeting = await visibleMeeting(ctx, input.id);
    const project = input.project ? await getProject(ctx, input.project) : null;
    const projectId = project?.id ?? null;
    const old = meeting.projectId;
    await ctx.audit.update("meeting", meeting, {
      projectId,
      meta: { ...meeting.meta, filedBy: ctx.actor.id },
    });
    if (meeting.seriesId) {
      const [series] = await ctx.db
        .select()
        .from(s.meetingSeries)
        .where(eq(s.meetingSeries.id, meeting.seriesId));
      if (series)
        await ctx.audit.update("meeting_series", series, {
          projectId,
          filedBy: ctx.actor.id,
        });
    }
    if (meeting.sourceId) {
      const [source] = await ctx.db
        .select()
        .from(s.source)
        .where(eq(s.source.id, meeting.sourceId));
      if (source) await ctx.audit.update("source", source, { projectId });
      const entries = await ctx.db
        .select()
        .from(s.timelineEntry)
        .where(eq(s.timelineEntry.sourceId, meeting.sourceId));
      const moved = entries.find((entry) => entry.projectId === old);
      if (moved && !entries.some((entry) => entry.projectId === projectId))
        await ctx.audit.update("timeline", moved, { projectId });
      const drafts = await ctx.db
        .select()
        .from(s.task)
        .where(
          and(
            eq(s.task.sourceId, meeting.sourceId),
            eq(s.task.status, "draft"),
            old ? eq(s.task.projectId, old) : isNull(s.task.projectId),
          ),
        );
      for (const task of drafts)
        await ctx.audit.update("task", task, {
          projectId,
          side: project?.tier === "produkt" ? task.side : null,
          updatedAt: stamp(ctx),
        });
    }
    return { id: meeting.id, project: project?.slug ?? null };
  },
});

const decide = defineOp({
  name: "meeting.decide",
  summary:
    "Decide whether Zack may process a meeting it asked about (external guests or private).",
  kind: "write",
  positional: ["id"],
  input: z.strictObject({
    id: recordId.describe("Meeting ID."),
    process: z
      .boolean()
      .describe(
        "true processes the meeting, false skips and deletes its text.",
      ),
  }),
  async handler(ctx, input) {
    human(ctx);
    const meeting = await visibleMeeting(ctx, input.id);
    participantOrOwner(ctx, meeting);
    if (meeting.state !== "asking")
      conflict("This meeting is not waiting for a decision.");
    const items = await ctx.db
      .select()
      .from(s.inboxItem)
      .where(
        and(
          eq(s.inboxItem.meetingId, meeting.id),
          isNull(s.inboxItem.clearedAt),
        ),
      );
    for (const item of items)
      await ctx.audit.update("inbox_item", item, {
        clearedAt: stamp(ctx),
        action: input.process ? "process" : "skip",
      });
    if (!input.process) {
      await removeSource(ctx, meeting);
      await ctx.audit.update("meeting", meeting, {
        state: "skipped",
        sourceId: null,
        meta: { ...meeting.meta, skippedBy: ctx.actor.id },
      });
      return { id: meeting.id, state: "skipped" };
    }
    const approved = await ctx.audit.update("meeting", meeting, {
      state: "waiting",
      meta: { ...meeting.meta, approvedBy: ctx.actor.id },
    });
    if (approved.pending === 0) await startMeeting(ctx, approved);
    return {
      id: meeting.id,
      state: approved.pending === 0 ? "processing" : "waiting",
    };
  },
});

/** Deletes a meeting's source and everything quoted from it. */
async function removeSource(ctx: RunContext, meeting: Meeting) {
  if (!meeting.sourceId) return;
  const sourceId = meeting.sourceId;
  const tasks = await ctx.db
    .select()
    .from(s.task)
    .where(eq(s.task.sourceId, sourceId));
  const [ai] = await ctx.db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(
      and(
        eq(s.actor.kind, "agent"),
        eq(s.actor.name, "Zack KI"),
        isNull(s.actor.ownerId),
      ),
    )
    .limit(1);
  for (const task of tasks) {
    // Quotes from the transcript go; accepted work stays, without the link.
    if (ai) {
      const quotes = await ctx.db
        .select()
        .from(s.comment)
        .where(
          and(eq(s.comment.taskId, task.id), eq(s.comment.authorId, ai.id)),
        );
      for (const quote of quotes) {
        await ctx.db
          .delete(s.inboxItem)
          .where(eq(s.inboxItem.commentId, quote.id));
        await ctx.audit.remove("comment", quote);
        await scrubHistory(ctx.db, "comment", quote.id, "body", ctx.audit);
      }
    }
    await ctx.audit.update("task", task, {
      sourceId: null,
      ...(task.status === "draft"
        ? { status: "trash", trashedAt: stamp(ctx) }
        : {}),
    });
  }
  const entries = await ctx.db
    .select()
    .from(s.timelineEntry)
    .where(eq(s.timelineEntry.sourceId, sourceId));
  for (const entry of entries) await ctx.audit.remove("timeline", entry);
  await ctx.db
    .update(s.portfolioSuggestion)
    .set({ sourceId: null })
    .where(eq(s.portfolioSuggestion.sourceId, sourceId));
  await ctx.db
    .update(s.idea)
    .set({ sourceId: null })
    .where(eq(s.idea.sourceId, sourceId));
  await ctx.db
    .update(s.aiUsage)
    .set({ sourceId: null })
    .where(eq(s.aiUsage.sourceId, sourceId));
  await ctx.db
    .update(s.meeting)
    .set({ sourceId: null })
    .where(eq(s.meeting.id, meeting.id));
  const [source] = await ctx.db
    .select()
    .from(s.source)
    .where(eq(s.source.id, sourceId));
  if (source) {
    await ctx.audit.remove("source", source);
    await scrubHistory(ctx.db, "source", sourceId, "text", ctx.audit);
  }
}

const remove = defineOp({
  name: "meeting.delete",
  summary:
    "Delete a meeting everywhere: transcript, quotes, timeline entries, cards and draft tasks. Accepted tasks stay. Participants or the owner.",
  kind: "write",
  positional: ["id"],
  input: z.strictObject({ id: recordId.describe("Meeting ID.") }),
  async handler(ctx, { id }) {
    human(ctx);
    const meeting = await visibleMeeting(ctx, id);
    participantOrOwner(ctx, meeting);
    await removeSource(ctx, meeting);
    const items = await ctx.db
      .select()
      .from(s.inboxItem)
      .where(eq(s.inboxItem.meetingId, meeting.id));
    for (const item of items) {
      await ctx.audit.remove("inbox_item", item);
      await scrubHistory(ctx.db, "inbox_item", item.id, "title", ctx.audit);
    }
    const [current] = await ctx.db
      .select()
      .from(s.meeting)
      .where(eq(s.meeting.id, id));
    // A tombstone keeps the platform ID, so the next sync does not bring it back.
    await ctx.audit.update("meeting", current, {
      title: "Gelöschtes Meeting",
      participants: [],
      summary: null,
      sourceId: null,
      state: "skipped",
      meta: { deletedAt: stamp(ctx), deletedBy: ctx.actor.id },
    });
    await scrubHistory(ctx.db, "meeting", id, "title", ctx.audit);
    await scrubHistory(ctx.db, "meeting", id, "participants", ctx.audit);
    await scrubHistory(ctx.db, "meeting", id, "summary", ctx.audit);
    return { id, deleted: true };
  },
});

const submit = defineOp({
  name: "meeting.submit",
  summary:
    "Submit your own extraction of a meeting the server could not process (no model key or budget). The same rules apply as for the model.",
  kind: "write",
  positional: ["id"],
  input: z.strictObject({
    id: recordId.describe("Meeting ID."),
    project: projectRef
      .nullable()
      .optional()
      .describe("Project the meeting is mainly about."),
    decisions: z
      .array(z.string().trim().min(1).max(160))
      .max(3)
      .describe("Decisions, German, one line each."),
    open: z
      .array(z.string().trim().min(1).max(160))
      .max(2)
      .describe("Open questions, German."),
    tasks: extractionResultSchema.shape.tasks.describe(
      "Tasks: title, assignee handle, dueOn and a verbatim quote from the meeting text as evidence.",
    ),
  }),
  async handler(ctx, input) {
    const meeting = await visibleMeeting(ctx, input.id);
    if (meeting.state !== "agent")
      conflict(
        "This meeting is not waiting for an agent.",
        "Read meeting.get; state must be agent.",
      );
    const [source] = meeting.sourceId
      ? await ctx.db
          .select()
          .from(s.source)
          .where(eq(s.source.id, meeting.sourceId))
      : [];
    if (!source?.text) conflict("The meeting text is no longer available.");
    for (const task of input.tasks)
      if (
        !normalizeEvidence(source.text).includes(
          normalizeEvidence(task.evidence),
        )
      )
        validation(
          `Evidence for "${task.title}" is not in the meeting text.`,
          "Copy a short exact quote from meeting.get with text: true.",
        );
    await applyResult(ctx, meeting, source, {
      tasks: input.tasks,
      timeline: [],
      meeting: {
        project: input.project ?? null,
        decisions: input.decisions,
        open: input.open,
      },
    });
    await ctx.audit.update("source", source, { status: "ready", error: null });
    if (meeting.meta.agentTask) {
      const [task] = await ctx.db
        .select()
        .from(s.task)
        .where(eq(s.task.num, Number(meeting.meta.agentTask)));
      if (task && task.status !== "done" && task.status !== "trash")
        await ctx.audit.update("task", task, {
          status: "done",
          doneAt: stamp(ctx),
          updatedAt: stamp(ctx),
        });
    }
    const after = await meetingTasks(ctx.db, meeting);
    return {
      id: meeting.id,
      state: "ready",
      tasks: after.map(({ num, title, status }) => ({ num, title, status })),
    };
  },
});

const briefing = defineOp({
  name: "meeting.briefing",
  summary:
    "Read your briefing for an upcoming meeting: last decisions, who owes what, open work with these people, what changed.",
  kind: "read",
  positional: ["id"],
  input: z.strictObject({
    id: recordId
      .optional()
      .describe(
        "Calendar event ID from the briefing card; omit for your next meeting.",
      ),
  }),
  async handler(ctx, { id }) {
    const me = viewer(ctx);
    const [event] = await ctx.db
      .select()
      .from(s.calendarEvent)
      .where(
        id
          ? and(eq(s.calendarEvent.id, id), eq(s.calendarEvent.actorId, me))
          : and(
              eq(s.calendarEvent.actorId, me),
              gte(s.calendarEvent.startsAt, ctx.now.toISOString()),
            ),
      )
      .orderBy(s.calendarEvent.startsAt)
      .limit(1);
    const row = found(event, "Calendar event");
    const brief = row.briefing ?? (await buildBriefing(ctx.db, row));
    return {
      id: row.id,
      title: row.title,
      startsAt: row.startsAt,
      briefing: brief ?? null,
    };
  },
});

export const meetingOps = [
  status,
  connect,
  disconnect,
  settingsOp,
  sync,
  list,
  get,
  search,
  accept,
  file,
  decide,
  remove,
  submit,
  briefing,
] as const;
