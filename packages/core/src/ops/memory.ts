import {
  and,
  count,
  desc,
  eq,
  gt,
  inArray,
  isNotNull,
  isNull,
  lt,
  ne,
  notInArray,
  or,
  sql,
} from "drizzle-orm";
import { z } from "zod";
import {
  createMemoryAssistant,
  type MemoryModelUsageReport,
} from "../ai/memory.ts";
import * as s from "../db/schema.ts";
import { conflict, forbidden, found, validation } from "../errors.ts";
import { Audit } from "../events.ts";
import { defineOp, type OpContext, type RunContext } from "./define.ts";
import {
  actorRef,
  date,
  datetime,
  daysAfter,
  getDoc,
  getProject,
  human,
  limit,
  owner,
  projectRef,
  recordId,
  slug,
  stamp,
  title,
  today,
} from "./fields.ts";
import {
  checkAgentDailyLimit,
  checkAgentMemorySafety,
  checkAgentNotesText,
  checkStandText,
  createDocSuggestion,
  docEffectiveOwnerId,
  docFreshnessAnchor,
  docReviewDays,
  findDuplicateDoc,
  freeDocSlug,
  getMemorySettings,
  getMonthlyModelBudget,
  requiresDocSuggestion,
  resolveDocBySlugOrAlias,
  syncDocLinks,
  touchProjectActivity,
} from "./memory-core.ts";
import { memoryVisibility } from "./memory-visibility.ts";
import { berlinDay } from "./routine-schedule.ts";
import { createTask } from "./tasks.ts";

export const docPlaybookStepSchema = z.strictObject({
  title: title.max(120),
  body: z.string().max(400).nullable().optional(),
  weight: z.enum(s.weight.enumValues).optional(),
  defaultAssignee: z.enum(["owner", "agent", "nobody"]).optional(),
  dayOffset: z.number().int().min(0).max(90).optional(),
  requiresApproval: z
    .boolean()
    .optional()
    .describe(
      "Marks irreversible step as needing human approval (braucht Freigabe).",
    ),
});

export const docPlaybookSchema = z.strictObject({
  purpose: z
    .string()
    .trim()
    .min(1)
    .max(400)
    .describe("What the playbook is for."),
  whenToUse: z
    .string()
    .trim()
    .min(1)
    .max(400)
    .describe("When to run this playbook."),
  requires: z
    .array(z.string().trim().min(1).max(120))
    .max(20)
    .default([])
    .describe("Capabilities or tools the runner must be able to reach."),
  steps: z
    .array(docPlaybookStepSchema)
    .min(1)
    .max(20)
    .describe("Ordered steps turned into tasks on a run."),
});

export async function markDigestLineResolved(
  ctx: RunContext,
  kind: s.MemoryDigestLine["kind"],
  actionId: string,
  resolution: string,
) {
  const openItems = await ctx.db
    .select({
      inbox: s.inboxItem,
      digest: s.memoryDigest,
    })
    .from(s.inboxItem)
    .innerJoin(
      s.memoryDigest,
      eq(s.memoryDigest.id, s.inboxItem.memoryDigestId),
    )
    .where(
      and(eq(s.inboxItem.kind, "memory_digest"), isNull(s.inboxItem.clearedAt)),
    );
  for (const { inbox, digest } of openItems) {
    let changed = false;
    const nextLines = digest.lines.map((line) => {
      if (line.kind === kind && line.actionId === actionId && !line.resolved) {
        changed = true;
        return { ...line, resolved: true, resolution };
      }
      return line;
    });
    if (!changed) continue;
    await ctx.db
      .update(s.memoryDigest)
      .set({ lines: nextLines })
      .where(eq(s.memoryDigest.id, digest.id));
    if (nextLines.every((l) => l.resolved)) {
      await ctx.audit.update("inbox_item", inbox, {
        clearedAt: stamp(ctx),
        action: "resolved",
      });
    }
  }
}

export async function recordPlaybookLearning(
  ctx: RunContext,
  task: typeof s.task.$inferSelect,
  note: string,
) {
  if (!task.playbookDocId || !note.trim()) return;
  const [doc] = await ctx.db
    .select()
    .from(s.doc)
    .where(eq(s.doc.id, task.playbookDocId))
    .limit(1);
  if (!doc || doc.archivedAt) return;
  const [proj] = task.projectId
    ? await ctx.db
        .select({ slug: s.project.slug })
        .from(s.project)
        .where(eq(s.project.id, task.projectId))
        .limit(1)
    : [undefined];
  const text = proj
    ? `[${proj.slug}] ${task.title}: ${note.trim()}`
    : `${task.title}: ${note.trim()}`;
  const trimmed = text.length > 1500 ? `${text.slice(0, 1499)}…` : text;
  await ctx.audit.insert("doc_entry", {
    docId: doc.id,
    at: stamp(ctx),
    kind: "learning",
    text: trimmed,
    source: `Z-${task.num}`,
    sourceRef: proj ? `project:${proj.slug}` : null,
    reviewState: "accepted",
    actorId: ctx.actor.id,
  });
  await syncDocLinks(ctx, doc.id);
}

const docRemember = defineOp({
  name: "doc.remember",
  summary:
    "Write back learned knowledge: routes to Verlauf, Stand/agentNotes suggestion, or draft page.",
  kind: "write",
  positional: ["text"],
  input: z.strictObject({
    doc: slug.optional().describe("Existing page slug (or old alias)."),
    project: projectRef
      .optional()
      .describe("Project slug to resolve or attach the page."),
    title: title
      .max(140)
      .optional()
      .describe("Page title when matching or proposing a new page."),
    text: z
      .string()
      .trim()
      .min(1)
      .max(1500)
      .describe("Short sourced fact or learning for Verlauf."),
    source: z
      .string()
      .trim()
      .min(1)
      .max(200)
      .describe("Where this came from, e.g. Z-12, meeting:2026-12-08, or URL."),
    sourceRef: z
      .string()
      .trim()
      .max(300)
      .optional()
      .describe("Optional canonical source link or reference."),
    quote: z
      .string()
      .trim()
      .max(500)
      .optional()
      .describe("Optional verbatim source quote."),
    saidBy: z.string().trim().max(120).optional().describe("Who stated this."),
    kind: z
      .enum(s.docEntryKind.enumValues)
      .optional()
      .describe("Verlauf entry kind (default note)."),
    at: datetime.optional().describe("When the event occurred (default now)."),
    standMd: z
      .string()
      .optional()
      .describe(
        "Optional updated human Stand (short pleasant German, <=1800 chars). Suggestion on human pages.",
      ),
    agentNotes: z
      .string()
      .optional()
      .describe(
        "Optional dense technical notes for agents (IDs, commands, edge cases, <=4000 chars). Suggestion on human pages.",
      ),
    standSources: z
      .array(z.string().trim().min(1).max(120))
      .max(30)
      .optional()
      .describe(
        "Verlauf entry IDs or source pointers that back the rewritten Stand.",
      ),
    entityType: z
      .string()
      .trim()
      .max(40)
      .optional()
      .describe(
        "Entity type if creating a new page (e.g. product, customer, process).",
      ),
  }),
  async handler(ctx, input) {
    const settings = await getMemorySettings(ctx);
    const vis = memoryVisibility(ctx.actor);
    const maxEntryLen = ctx.actor.kind === "agent" ? 600 : 1500;
    const textLen = Array.from(input.text).length;
    if (textLen > maxEntryLen) {
      const hint = `Shorten the Verlauf entry to at most ${maxEntryLen} characters.`;
      validation(`Too long: ${textLen}/${maxEntryLen}. ${hint}`, hint);
    }
    if (input.standMd !== undefined) {
      checkStandText(ctx, input.standMd, settings.standMaxChars);
      checkAgentMemorySafety(ctx, input.standMd, "stand");
    }
    if (input.agentNotes !== undefined) {
      checkAgentNotesText(input.agentNotes, settings.agentNotesMaxChars);
      checkAgentMemorySafety(ctx, input.agentNotes, "agentNotes");
    }
    checkAgentMemorySafety(ctx, input.text, "verlauf");

    const project = input.project ? await getProject(ctx, input.project) : null;
    let target: typeof s.doc.$inferSelect | null = null;
    if (input.doc) {
      target = await resolveDocBySlugOrAlias(ctx, input.doc);
      if (!target) found(undefined, "Document");
    } else if (input.title) {
      const dup = await findDuplicateDoc(ctx, {
        title: input.title,
        standMd: input.standMd,
      });
      if (dup) {
        const [matched] = await ctx.db
          .select()
          .from(s.doc)
          .where(and(eq(s.doc.id, dup.id), vis.canSeeDoc()))
          .limit(1);
        target = matched ?? null;
      }
    } else if (project) {
      const [projDoc] = await ctx.db
        .select()
        .from(s.doc)
        .where(
          and(
            vis.canSeeDoc(),
            eq(s.doc.projectId, project.id),
            isNull(s.doc.archivedAt),
            eq(s.doc.draft, false),
          ),
        )
        .orderBy(
          sql`case when ${s.doc.kind} = 'entity' then 0 else 1 end`,
          desc(s.doc.standUpdatedAt),
          desc(s.doc.updatedAt),
        )
        .limit(1);
      target = projDoc ?? null;
    }

    const entryAt = input.at ?? stamp(ctx);

    if (target) {
      const [existingEntry] = await ctx.db
        .select()
        .from(s.docEntry)
        .where(
          and(
            eq(s.docEntry.docId, target.id),
            ne(s.docEntry.reviewState, "rejected"),
            sql`lower(trim(${s.docEntry.text})) = lower(trim(${input.text}))`,
            sql`lower(trim(${s.docEntry.source})) = lower(trim(${input.source}))`,
          ),
        )
        .limit(1);

      const entry =
        existingEntry ??
        (await ctx.audit.insert("doc_entry", {
          docId: target.id,
          at: entryAt,
          kind: input.kind ?? "note",
          text: input.text,
          source: input.source,
          sourceRef: input.sourceRef ?? null,
          quote: input.quote ?? null,
          saidBy: input.saidBy ?? null,
          reviewState: "accepted",
          actorId: ctx.actor.id,
        }));

      if (target.fadedAt) {
        await ctx.audit.update("doc", target, {
          fadedAt: null,
          updatedAt: stamp(ctx),
          updatedBy: ctx.actor.id,
        });
      }
      await touchProjectActivity(ctx, target.projectId ?? project?.id);

      let suggestionId: string | undefined;
      let outcome: "verlauf" | "verlauf+stand" | "verlauf+suggestion" =
        "verlauf";

      const patch: { standMd?: string; agentNotes?: string } = {};
      if (input.standMd !== undefined && input.standMd !== target.standMd)
        patch.standMd = input.standMd;
      if (
        input.agentNotes !== undefined &&
        input.agentNotes !== target.agentNotes
      )
        patch.agentNotes = input.agentNotes;

      if (Object.keys(patch).length > 0) {
        if (await requiresDocSuggestion(ctx, target, patch)) {
          const suggestion = await createDocSuggestion(
            ctx,
            target,
            patch,
            `Vorschlag (${input.source}): ${input.text.slice(0, 120)}`,
          );
          suggestionId = suggestion.suggestionId;
          outcome = "verlauf+suggestion";
        } else {
          const now = stamp(ctx);
          const nextSources = input.standSources
            ? [...new Set([...input.standSources, entry.id])]
            : patch.standMd !== undefined
              ? [...new Set([...(target.standSources ?? []), entry.id])].slice(
                  -30,
                )
              : undefined;
          const updated = await ctx.audit.update("doc", target, {
            ...(patch.standMd !== undefined
              ? {
                  standMd: patch.standMd,
                  standUpdatedAt: now,
                  standUpdatedBy: ctx.actor.id,
                }
              : {}),
            ...(patch.agentNotes !== undefined
              ? {
                  agentNotes: patch.agentNotes,
                  agentNotesUpdatedAt: now,
                  agentNotesUpdatedBy: ctx.actor.id,
                }
              : {}),
            ...(nextSources ? { standSources: nextSources } : {}),
            updatedBy: ctx.actor.id,
            updatedAt: new Date(
              Math.max(ctx.now.getTime(), Date.parse(target.updatedAt) + 1),
            ).toISOString(),
            staleFlaggedAt: null,
            fadedAt: null,
          });
          await ctx.audit.insert("doc_version", {
            docId: updated.id,
            title: updated.title,
            standMd: updated.standMd,
            agentNotes: updated.agentNotes,
            bodyMd: updated.bodyMd,
            actorId: ctx.actor.id,
            at: now,
          });
          outcome = "verlauf+stand";
        }
      }

      await syncDocLinks(ctx, target.id);
      return {
        outcome,
        doc: target.slug,
        entryId: entry.id,
        deduplicated: Boolean(existingEntry),
        ...(suggestionId ? { suggestionId } : {}),
      };
    }

    if (!input.title) {
      validation(
        "Pass doc (existing slug), project (with an existing page), or title to propose a new page.",
      );
    }

    await checkAgentDailyLimit(ctx, "page", settings);
    const isAgent = ctx.actor.kind === "agent";
    const ownerId =
      isAgent && ctx.actor.ownerId ? ctx.actor.ownerId : ctx.actor.id;
    const docSlug = await freeDocSlug(ctx, input.title);
    const now = stamp(ctx);
    const created = await ctx.audit.insert("doc", {
      slug: docSlug,
      title: input.title,
      kind: "entity",
      entityType: input.entityType ?? null,
      projectId: project?.id ?? null,
      ownerId,
      draft: isAgent,
      standMd: input.standMd ?? null,
      standUpdatedAt: input.standMd ? now : null,
      standUpdatedBy: input.standMd ? ctx.actor.id : null,
      standSources: input.standSources ?? [],
      agentNotes: input.agentNotes ?? null,
      agentNotesUpdatedAt: input.agentNotes ? now : null,
      agentNotesUpdatedBy: input.agentNotes ? ctx.actor.id : null,
      verifiedAt: isAgent ? null : now,
      verifiedBy: isAgent ? null : ctx.actor.id,
      bodyMd: "",
      createdBy: ctx.actor.id,
      updatedBy: ctx.actor.id,
      updatedAt: now,
    });
    await ctx.audit.insert("doc_version", {
      docId: created.id,
      title: created.title,
      standMd: created.standMd,
      agentNotes: created.agentNotes,
      bodyMd: created.bodyMd,
      actorId: ctx.actor.id,
      at: now,
    });
    const entry = await ctx.audit.insert("doc_entry", {
      docId: created.id,
      at: entryAt,
      kind: input.kind ?? "note",
      text: input.text,
      source: input.source,
      sourceRef: input.sourceRef ?? null,
      quote: input.quote ?? null,
      saidBy: input.saidBy ?? null,
      reviewState: "accepted",
      actorId: ctx.actor.id,
    });
    await syncDocLinks(ctx, created.id);
    await touchProjectActivity(ctx, created.projectId);
    return {
      outcome: isAgent ? ("draft" as const) : ("created" as const),
      doc: created.slug,
      entryId: entry.id,
      draft: created.draft,
    };
  },
});

const docVerify = defineOp({
  name: "doc.verify",
  summary: "Confirm a wiki page is still current and wake it if faded.",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({
    slug,
    verifyEveryDays: z
      .number()
      .int()
      .min(7)
      .max(730)
      .nullable()
      .optional()
      .describe("Optional per-page review interval in days."),
  }),
  async handler(ctx, { slug, verifyEveryDays }) {
    human(ctx);
    const doc = await getDoc(ctx, slug);
    const now = stamp(ctx);
    const updated = await ctx.audit.update("doc", doc, {
      verifiedAt: now,
      verifiedBy: ctx.actor.id,
      staleFlaggedAt: null,
      fadedAt: null,
      draft: false,
      ...(verifyEveryDays !== undefined ? { verifyEveryDays } : {}),
    });
    await markDigestLineResolved(ctx, "stale_doc", doc.slug, "verified");
    await touchProjectActivity(ctx, doc.projectId);
    return updated;
  },
});

const docApprove = defineOp({
  name: "doc.approve",
  summary: "Approve an agent draft wiki page.",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({ slug }),
  async handler(ctx, { slug }) {
    human(ctx);
    const doc = await getDoc(ctx, slug);
    if (!doc.draft) return doc;
    const now = stamp(ctx);
    const updated = await ctx.audit.update("doc", doc, {
      draft: false,
      ownerId: doc.ownerId ?? ctx.actor.id,
      verifiedAt: now,
      verifiedBy: ctx.actor.id,
      staleFlaggedAt: null,
      fadedAt: null,
    });
    await markDigestLineResolved(ctx, "doc_draft", doc.slug, "approved");
    await touchProjectActivity(ctx, doc.projectId);
    return updated;
  },
});

const docReject = defineOp({
  name: "doc.reject",
  summary: "Reject and archive an agent draft wiki page.",
  kind: "destructive",
  positional: ["slug"],
  input: z.strictObject({ slug }),
  async handler(ctx, { slug }) {
    human(ctx);
    const doc = await getDoc(ctx, slug);
    if (!doc.draft)
      conflict("Only draft pages can be rejected. Use doc.archive instead.");
    const updated = await ctx.audit.update("doc", doc, {
      archivedAt: stamp(ctx),
    });
    await markDigestLineResolved(ctx, "doc_draft", doc.slug, "rejected");
    return updated;
  },
});

const docRunPlaybook = defineOp({
  name: "doc.run_playbook",
  summary: "Start a playbook for a project, creating linked tasks.",
  kind: "write",
  positional: ["slug", "project"],
  input: z.strictObject({
    slug,
    project: projectRef,
  }),
  async handler(ctx, { slug, project: projectSlug }) {
    const doc = await getDoc(ctx, slug);
    if (doc.kind !== "playbook" || !doc.playbook?.steps?.length)
      validation(
        "This page is not a playbook with steps.",
        "Create a playbook page with kind: playbook and playbook.steps first.",
      );
    if (doc.archivedAt || doc.draft)
      conflict("Approve or restore the playbook before running it.");
    const project = await getProject(ctx, projectSlug);
    if (project.archivedAt) conflict("Choose an active project.");
    await touchProjectActivity(ctx, project.id);

    const ownerId = await docEffectiveOwnerId(ctx, doc);
    const [ownerActor] = await ctx.db
      .select()
      .from(s.actor)
      .where(eq(s.actor.id, ownerId))
      .limit(1);
    const [ownerAgent] = await ctx.db
      .select()
      .from(s.actor)
      .where(
        and(
          eq(s.actor.kind, "agent"),
          eq(s.actor.ownerId, ownerId),
          isNull(s.actor.disabledAt),
        ),
      )
      .limit(1);

    const createdTasks: Array<{
      num: number;
      title: string;
      status: string;
      assignee: string | null;
      requiresApproval: boolean;
    }> = [];

    for (const step of doc.playbook.steps) {
      const requiresApproval = Boolean(step.requiresApproval);
      const weight = step.weight ?? (requiresApproval ? "big" : "easy");
      let assigneeHandle: string | null = null;
      if (step.defaultAssignee === "owner") {
        assigneeHandle = ownerActor?.handle ?? ctx.actor.handle;
      } else if (step.defaultAssignee === "agent") {
        assigneeHandle =
          weight === "hard"
            ? (ownerActor?.handle ?? null)
            : ctx.actor.kind === "agent"
              ? ctx.actor.handle
              : (ownerAgent?.handle ?? null);
      }
      const dueOn =
        step.dayOffset && step.dayOffset > 0
          ? daysAfter(new Date(today(ctx)), step.dayOffset)
              .toISOString()
              .slice(0, 10)
          : undefined;
      const tags = [
        `playbook:${doc.slug}`,
        ...(requiresApproval ? ["braucht-freigabe"] : []),
      ];

      const task = await createTask(ctx, {
        title: step.title,
        body: step.body ?? `Playbook: [[${doc.slug}]]`,
        project: project.slug,
        weight,
        assignee: assigneeHandle,
        dueOn,
        tags,
        playbookDocId: doc.id,
      });
      createdTasks.push({
        num: task.num,
        title: task.title,
        status: task.status,
        assignee: assigneeHandle,
        requiresApproval,
      });
    }

    await ctx.audit.insert("doc_entry", {
      docId: doc.id,
      at: stamp(ctx),
      kind: "note",
      text: `Gestartet für [[project:${project.slug}]] (${createdTasks.length} Aufgaben: ${createdTasks.map((t) => `[[Z-${t.num}]]`).join(", ")}).`,
      source: `project:${project.slug}`,
      reviewState: "accepted",
      actorId: ctx.actor.id,
    });
    await syncDocLinks(ctx, doc.id);

    return {
      playbook: doc.slug,
      project: project.slug,
      tasks: createdTasks,
    };
  },
});

const projectWake = defineOp({
  name: "project.wake",
  summary: "Wake a dormant or archived project.",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({ slug: projectRef }),
  async handler(ctx, { slug }) {
    const project = await getProject(ctx, slug);
    const now = stamp(ctx);
    const updated =
      project.dormantAt || project.archivedAt
        ? await ctx.audit.update("project", project, {
            dormantAt: null,
            archivedAt: null,
            lastActivityAt: now,
          })
        : project;
    await markDigestLineResolved(ctx, "dormant_project", project.slug, "woken");
    return updated;
  },
});

const docSettingsGet = defineOp({
  name: "doc.settings_get",
  summary:
    "Read workspace memory, decay, agent limits and monthly model budget/spend.",
  kind: "read",
  input: z.strictObject({}),
  async handler(ctx) {
    const settings = await getMemorySettings(ctx);
    const modelBudget = await getMonthlyModelBudget(ctx, settings);
    return { ...settings, modelBudget };
  },
});

const docSettingsSet = defineOp({
  name: "doc.settings_set",
  summary:
    "Update workspace memory, decay, agent limits and monthly model budget.",
  kind: "write",
  input: z.strictObject({
    projectDormantDays: z.number().int().min(1).max(365).optional(),
    pageVerifyDays: z.number().int().min(7).max(730).optional(),
    playbookVerifyDays: z.number().int().min(7).max(365).optional(),
    staleFadeGraceDays: z.number().int().min(1).max(180).optional(),
    draftExpireDays: z.number().int().min(1).max(180).optional(),
    agentMaxPagesPerDay: z.number().int().min(1).max(100).optional(),
    agentMaxSuggestionsPerDay: z.number().int().min(1).max(200).optional(),
    standMaxChars: z.number().int().min(300).max(4000).optional(),
    agentNotesMaxChars: z.number().int().min(500).max(12000).optional(),
    oversizedDocChars: z.number().int().min(2000).max(100000).optional(),
    standDriftEntries: z.number().int().min(1).max(50).optional(),
    upkeepHourBerlin: z.number().int().min(0).max(23).optional(),
    digestHourBerlin: z.number().int().min(0).max(23).optional(),
    monthlyModelBudgetCents: z
      .number()
      .int()
      .min(0)
      .max(1000000)
      .optional()
      .describe(
        "Monthly server model budget in cents (default 3000 = €30; 0 disables server model).",
      ),
  }),
  async handler(ctx, input) {
    owner(ctx);
    const [existing] = await ctx.db
      .select()
      .from(s.memorySettings)
      .where(eq(s.memorySettings.id, s.memorySettingsId))
      .limit(1);
    if (!existing) {
      await ctx.audit.insert("memory_settings", {
        id: s.memorySettingsId,
        ...input,
      });
    } else if (Object.keys(input).length > 0) {
      await ctx.audit.update("memory_settings", existing, input);
    }
    const settings = await getMemorySettings(ctx);
    return {
      ...settings,
      modelBudget: await getMonthlyModelBudget(ctx, settings),
    };
  },
});

function berlinHour(now: Date): number {
  const parts = new Intl.DateTimeFormat("en-GB", {
    timeZone: "Europe/Berlin",
    hour: "2-digit",
    hour12: false,
  }).formatToParts(now);
  return Number(parts.find((p) => p.type === "hour")?.value ?? 0);
}

async function computeProjectLastActivity(
  ctx: OpContext,
  project: typeof s.project.$inferSelect,
): Promise<number> {
  const [taskMax, commentMax, docMax, entryMax, tlMax, timeMax] =
    await Promise.all([
      ctx.db
        .select({ at: sql<string | null>`max(${s.task.updatedAt})` })
        .from(s.task)
        .where(eq(s.task.projectId, project.id)),
      ctx.db
        .select({ at: sql<string | null>`max(${s.comment.createdAt})` })
        .from(s.comment)
        .innerJoin(s.task, eq(s.task.id, s.comment.taskId))
        .where(eq(s.task.projectId, project.id)),
      ctx.db
        .select({ at: sql<string | null>`max(${s.doc.updatedAt})` })
        .from(s.doc)
        .where(eq(s.doc.projectId, project.id)),
      ctx.db
        .select({ at: sql<string | null>`max(${s.docEntry.createdAt})` })
        .from(s.docEntry)
        .innerJoin(s.doc, eq(s.doc.id, s.docEntry.docId))
        .where(eq(s.doc.projectId, project.id)),
      ctx.db
        .select({ at: sql<string | null>`max(${s.timelineEntry.at})` })
        .from(s.timelineEntry)
        .where(eq(s.timelineEntry.projectId, project.id)),
      ctx.db
        .select({ at: sql<string | null>`max(${s.timeEntry.updatedAt})` })
        .from(s.timeEntry)
        .where(eq(s.timeEntry.projectId, project.id)),
    ]);
  const candidates = [
    project.createdAt,
    project.statusAt,
    project.lastActivityAt,
    taskMax[0]?.at,
    commentMax[0]?.at,
    docMax[0]?.at,
    entryMax[0]?.at,
    tlMax[0]?.at,
    timeMax[0]?.at,
  ]
    .filter((v): v is string => Boolean(v))
    .map((v) => Date.parse(v))
    .filter((n) => Number.isFinite(n));
  return Math.max(...candidates, Date.parse(project.createdAt));
}

function detectStandAgentDrift(doc: typeof s.doc.$inferSelect): boolean {
  if (!doc.standMd?.trim() || !doc.agentNotes?.trim()) return false;
  const standAt = doc.standUpdatedAt ? Date.parse(doc.standUpdatedAt) : 0;
  const agentAt = doc.agentNotesUpdatedAt
    ? Date.parse(doc.agentNotesUpdatedAt)
    : 0;
  // Flag if the two faces diverged in age by more than 7 days, or if numeric/currency/status markers contradict.
  if (
    standAt > 0 &&
    agentAt > 0 &&
    Math.abs(standAt - agentAt) > 7 * 86_400_000
  )
    return true;
  const polarityPairs: Array<[RegExp, RegExp]> = [
    [
      /\b(?:aktiv|live|läuft)\b/i,
      /\b(?:eingestellt|pausiert|geparkt|deprecated|disabled)\b/i,
    ],
    [
      /\b(?:eingestellt|pausiert|geparkt|deprecated|disabled)\b/i,
      /\b(?:aktiv|live|läuft)\b/i,
    ],
  ];
  for (const [reA, reB] of polarityPairs) {
    if (reA.test(doc.standMd) && reB.test(doc.agentNotes)) return true;
  }
  return false;
}

export async function runMemoryUpkeep(
  ctx: RunContext,
  opts: { scheduled?: boolean; force?: boolean; adoptPlaybook?: string } = {},
) {
  const settings = await getMemorySettings(ctx);
  const dayBerlin = berlinDay(ctx.now);
  const monthBerlin = dayBerlin.slice(0, 7);
  const hour = berlinHour(ctx.now);

  const [priorRun] = await ctx.db
    .select()
    .from(s.memoryUpkeepRun)
    .where(eq(s.memoryUpkeepRun.dayBerlin, dayBerlin))
    .limit(1);

  if (opts.scheduled && !opts.force && !opts.adoptPlaybook) {
    if (priorRun || hour < settings.upkeepHourBerlin) {
      return {
        skipped: true,
        dayBerlin,
        dormantProjects: [] as string[],
        staleFlagged: [] as string[],
        fadedPages: [] as string[],
        expiredDrafts: 0,
        expiredSuggestions: 0,
        lint: {
          staleStand: [] as string[],
          agentNotesDrift: [] as string[],
          nearDuplicates: [] as Array<{
            a: string;
            b: string;
            similarity: number;
          }>,
          brokenLinks: [] as Array<{ doc: string; target: string }>,
          orphans: [] as string[],
          oversized: [] as string[],
        },
        modelSuggestionsCreated: 0,
        modelCostCents: 0,
        upkeepTasksCreated: 0,
        digestsCreated: 0,
      };
    }
  } else if (priorRun && !opts.force && !opts.adoptPlaybook) {
    return {
      skipped: true,
      dayBerlin,
      ...(priorRun.summary as Record<string, unknown>),
    };
  }

  const nowIso = stamp(ctx);
  const todayDate = today(ctx);
  const dormantProjects: string[] = [];
  const staleFlagged: string[] = [];
  const fadedPages: string[] = [];
  let expiredDrafts = 0;
  let expiredSuggestions = 0;
  let modelSuggestionsCreated = 0;
  let modelCostCents = 0;
  let upkeepTasksCreated = 0;
  let digestsCreated = 0;

  const assistant =
    ctx.memoryAssistant !== undefined
      ? ctx.memoryAssistant
      : createMemoryAssistant(process.env);
  let budget = await getMonthlyModelBudget(ctx, settings);
  const canCallModel = () => Boolean(assistant && !budget.exhausted);
  const recordUsage = async (
    job: "stand_refresh" | "merge_proposal" | "playbook_adopt" | "intake_sort",
    usage: MemoryModelUsageReport,
    docId?: string,
  ) => {
    await ctx.db.insert(s.memoryModelUsage).values({
      monthBerlin,
      job,
      model: usage.model,
      inputTokens: usage.inputTokens,
      outputTokens: usage.outputTokens,
      costCents: usage.costCents,
      docId: docId ?? null,
    });
    modelCostCents = Number((modelCostCents + usage.costCents).toFixed(4));
    budget = await getMonthlyModelBudget(ctx, settings);
  };

  // 1. Project dormancy (14d default; exempt if work in progress, upcoming due date, or active child).
  const activeProjects = await ctx.db
    .select()
    .from(s.project)
    .where(and(isNull(s.project.archivedAt), isNull(s.project.dormantAt)));

  const orderedProjects = [
    ...activeProjects.filter((p) => p.parentId !== null),
    ...activeProjects.filter((p) => p.parentId === null),
  ];
  const newlyDormantIds = new Set<string>();

  for (const proj of orderedProjects) {
    const [exemptTask] = await ctx.db
      .select({ id: s.task.id })
      .from(s.task)
      .where(
        and(
          eq(s.task.projectId, proj.id),
          or(
            eq(s.task.status, "doing"),
            and(
              notInArray(s.task.status, ["done", "trash"]),
              isNotNull(s.task.dueOn),
              sql`${s.task.dueOn} >= ${todayDate}`,
            ),
          ),
        ),
      )
      .limit(1);
    if (exemptTask) continue;

    const activeChild = activeProjects.some(
      (c) => c.parentId === proj.id && !newlyDormantIds.has(c.id),
    );
    if (activeChild) continue;

    const lastMs = await computeProjectLastActivity(ctx, proj);
    const dormantCutoff =
      ctx.now.getTime() - settings.projectDormantDays * 86_400_000;
    if (lastMs <= dormantCutoff) {
      await ctx.audit.update("project", proj, { dormantAt: nowIso });
      await ctx.audit.flush(`Marked inactive project ${proj.slug} dormant.`);
      dormantProjects.push(proj.slug);
      newlyDormantIds.add(proj.id);
    }
  }

  // 2. Page staleness & fading.
  const liveDocs = await ctx.db
    .select()
    .from(s.doc)
    .where(and(isNull(s.doc.archivedAt), eq(s.doc.draft, false)));

  for (const doc of liveDocs) {
    const reviewMs = docReviewDays(doc, settings) * 86_400_000;
    const anchorMs = Date.parse(docFreshnessAnchor(doc));
    if (!doc.staleFlaggedAt && ctx.now.getTime() - anchorMs > reviewMs) {
      await ctx.audit.update("doc", doc, { staleFlaggedAt: nowIso });
      await ctx.audit.flush(`Flagged stale page ${doc.slug}.`);
      staleFlagged.push(doc.slug);
    } else if (
      doc.staleFlaggedAt &&
      !doc.fadedAt &&
      ctx.now.getTime() - Date.parse(doc.staleFlaggedAt) >=
        settings.staleFadeGraceDays * 86_400_000
    ) {
      await ctx.audit.update("doc", doc, { fadedAt: nowIso });
      await ctx.audit.flush(`Faded unverified page ${doc.slug}.`);
      fadedPages.push(doc.slug);
    }
  }

  // 3. Expire stale draft pages & unresolved doc suggestions (14d default).
  const expireCutoff = daysAfter(
    ctx.now,
    -settings.draftExpireDays,
  ).toISOString();
  const oldDraftDocs = await ctx.db
    .select()
    .from(s.doc)
    .where(
      and(
        eq(s.doc.draft, true),
        isNull(s.doc.archivedAt),
        lt(s.doc.createdAt, expireCutoff),
      ),
    );
  for (const draft of oldDraftDocs) {
    await ctx.audit.update("doc", draft, { archivedAt: nowIso });
    await ctx.audit.flush(`Expired stale draft page ${draft.slug}.`);
    expiredDrafts++;
  }

  const oldSuggestions = await ctx.db
    .select()
    .from(s.docSuggestion)
    .where(
      and(
        isNull(s.docSuggestion.resolvedAt),
        lt(s.docSuggestion.createdAt, expireCutoff),
      ),
    );
  for (const sug of oldSuggestions) {
    await ctx.audit.update("doc_suggestion", sug, {
      resolvedAt: nowIso,
      resolution: "expired",
    });
    await ctx.audit.flush("Expired stale page suggestion.");
    expiredSuggestions++;
  }

  // 4. Deterministic Wiki Lint (zero LLM!).
  const visibleDocs = await ctx.db
    .select()
    .from(s.doc)
    .where(
      and(
        isNull(s.doc.archivedAt),
        eq(s.doc.draft, false),
        isNull(s.doc.fadedAt),
      ),
    );

  const staleStand: string[] = [];
  const agentNotesDrift: string[] = [];
  const oversized: string[] = [];
  const orphans: string[] = [];

  for (const doc of visibleDocs) {
    const standAnchor = doc.standUpdatedAt ?? doc.createdAt;
    const [{ newerCount }] = await ctx.db
      .select({ newerCount: count() })
      .from(s.docEntry)
      .where(
        and(
          eq(s.docEntry.docId, doc.id),
          eq(s.docEntry.reviewState, "accepted"),
          gt(s.docEntry.createdAt, standAnchor),
        ),
      );
    if (newerCount >= settings.standDriftEntries) staleStand.push(doc.slug);

    if (detectStandAgentDrift(doc)) agentNotesDrift.push(doc.slug);

    if (
      Array.from(doc.bodyMd).length > settings.oversizedDocChars ||
      (doc.standMd &&
        Array.from(doc.standMd).length > settings.standMaxChars) ||
      (doc.agentNotes &&
        Array.from(doc.agentNotes).length > settings.agentNotesMaxChars)
    ) {
      oversized.push(doc.slug);
    }

    if (doc.kind === "entity" && !doc.projectId && !doc.parentId) {
      const [{ incoming }] = await ctx.db
        .select({ incoming: count() })
        .from(s.docLink)
        .where(eq(s.docLink.targetDocId, doc.id));
      if (incoming === 0) orphans.push(doc.slug);
    }
  }

  const brokenRows = await ctx.db
    .select({ doc: s.doc.slug, target: s.docLink.rawTarget })
    .from(s.docLink)
    .innerJoin(s.doc, eq(s.doc.id, s.docLink.fromDocId))
    .where(
      and(
        isNull(s.doc.archivedAt),
        eq(s.doc.draft, false),
        isNull(s.docLink.targetDocId),
        isNull(s.docLink.targetProjectId),
        isNull(s.docLink.targetTaskId),
      ),
    )
    .limit(30);

  const nearDuplicates: Array<{ a: string; b: string; similarity: number }> =
    [];
  if (visibleDocs.length >= 2) {
    const dupPairs: unknown = await ctx.db.execute(sql`
      select a.slug as slug_a, b.slug as slug_b,
             similarity(lower(a.title), lower(b.title))::float as sim
      from doc a
      join doc b on a.id < b.id
      where a.archived_at is null and b.archived_at is null
        and a.draft = false and b.draft = false
        and a.faded_at is null and b.faded_at is null
        and similarity(lower(a.title), lower(b.title)) >= 0.65
      order by sim desc
      limit 10
    `);
    const rows: Array<{ slug_a: string; slug_b: string; sim: number }> =
      Array.isArray(dupPairs)
        ? dupPairs
        : ((
            dupPairs as {
              rows?: Array<{ slug_a: string; slug_b: string; sim: number }>;
            }
          )?.rows ?? []);
    for (const pair of rows) {
      nearDuplicates.push({
        a: pair.slug_a,
        b: pair.slug_b,
        similarity: Number(pair.sim.toFixed(2)),
      });
    }
  }

  // 5. Reading/writing jobs: run through packages/core/src/ai when key & budget are available
  // (output ONLY as doc_suggestion, never direct rewrite); fall back to small agent task otherwise.
  const activeAgents = await ctx.db
    .select()
    .from(s.actor)
    .where(and(eq(s.actor.kind, "agent"), isNull(s.actor.disabledAt)));
  const docBySlug = new Map(visibleDocs.map((d) => [d.slug, d]));

  async function hasOpenDocSuggestion(docId: string) {
    const [open] = await ctx.db
      .select({ id: s.docSuggestion.id })
      .from(s.docSuggestion)
      .where(
        and(
          eq(s.docSuggestion.docId, docId),
          isNull(s.docSuggestion.resolvedAt),
        ),
      )
      .limit(1);
    return Boolean(open);
  }

  async function ensureUpkeepTask(
    tag: string,
    taskTitle: string,
    taskBody: string,
    ownerId: string,
    projectId: string | null,
  ) {
    const [existing] = await ctx.db
      .select({ id: s.task.id })
      .from(s.task)
      .where(
        and(
          notInArray(s.task.status, ["done", "trash"]),
          sql`${tag} = any(${s.task.tags})`,
        ),
      )
      .limit(1);
    if (existing) return;
    const agent =
      activeAgents.find((a) => a.ownerId === ownerId) ??
      activeAgents[0] ??
      null;
    const [proj] = projectId
      ? await ctx.db
          .select({ slug: s.project.slug })
          .from(s.project)
          .where(eq(s.project.id, projectId))
          .limit(1)
      : [undefined];
    const task = await ctx.audit.insert("task", {
      title: taskTitle.slice(0, 100),
      body: taskBody.slice(0, 400),
      projectId: proj ? projectId : null,
      weight: "easy",
      priority: "low",
      status: "todo",
      assigneeId: agent?.id ?? null,
      creatorId: ownerId,
      tags: ["upkeep", tag],
      plannedOn: agent ? todayDate : null,
      updatedAt: nowIso,
    });
    await ctx.audit.flush(`Created upkeep task Z-${task.num}.`);
    upkeepTasksCreated++;
  }

  // Optional targeted playbook adoption of an existing free-text how-to page.
  if (opts.adoptPlaybook) {
    const targetDoc = await getDoc(ctx, opts.adoptPlaybook);
    const ownerId = await docEffectiveOwnerId(ctx, targetDoc);
    if (
      canCallModel() &&
      assistant &&
      !(await hasOpenDocSuggestion(targetDoc.id))
    ) {
      try {
        const res = await assistant.adoptPlaybook({
          slug: targetDoc.slug,
          title: targetDoc.title,
          bodyMd: targetDoc.bodyMd,
          standMd: targetDoc.standMd,
        });
        await recordUsage("playbook_adopt", res.usage, targetDoc.id);
        await createDocSuggestion(
          ctx,
          targetDoc,
          {
            kind: "playbook",
            playbook: res.playbook,
            ...(res.standMd ? { standMd: res.standMd } : {}),
          },
          res.reason,
        );
        await ctx.audit.flush(
          `Proposed playbook adoption for ${targetDoc.slug}.`,
        );
        modelSuggestionsCreated++;
      } catch {
        await ensureUpkeepTask(
          `upkeep:playbook:${targetDoc.id}`,
          `Seite „${targetDoc.title}“ als Playbook strukturieren`,
          `- Lies \`doc.get ${targetDoc.slug}\` und schlage mit \`doc.update ${targetDoc.slug} --kind playbook\` eine strukturierte Playbook-Fassung vor.`,
          ownerId,
          targetDoc.projectId,
        );
      }
    } else if (!(await hasOpenDocSuggestion(targetDoc.id))) {
      await ensureUpkeepTask(
        `upkeep:playbook:${targetDoc.id}`,
        `Seite „${targetDoc.title}“ als Playbook strukturieren`,
        `- Lies \`doc.get ${targetDoc.slug}\` und schlage mit \`doc.update ${targetDoc.slug} --kind playbook\` eine strukturierte Playbook-Fassung vor.`,
        ownerId,
        targetDoc.projectId,
      );
    }
  }

  for (const slugItem of staleStand.slice(0, 5)) {
    const doc = docBySlug.get(slugItem);
    if (!doc) continue;
    const ownerId = await docEffectiveOwnerId(ctx, doc);
    if (canCallModel() && assistant && !(await hasOpenDocSuggestion(doc.id))) {
      try {
        const recentEntries = await ctx.db
          .select({
            id: s.docEntry.id,
            at: s.docEntry.at,
            kind: s.docEntry.kind,
            source: s.docEntry.source,
            text: s.docEntry.text,
          })
          .from(s.docEntry)
          .where(
            and(
              eq(s.docEntry.docId, doc.id),
              eq(s.docEntry.reviewState, "accepted"),
            ),
          )
          .orderBy(desc(s.docEntry.at))
          .limit(12);
        const res = await assistant.refreshStand({
          slug: doc.slug,
          title: doc.title,
          currentStandMd: doc.standMd,
          currentAgentNotes: doc.agentNotes,
          recentEntries,
          standMaxChars: settings.standMaxChars,
          agentNotesMaxChars: settings.agentNotesMaxChars,
        });
        await recordUsage("stand_refresh", res.usage, doc.id);
        await createDocSuggestion(
          ctx,
          doc,
          {
            standMd: res.standMd,
            ...(res.agentNotes !== undefined &&
            res.agentNotes !== doc.agentNotes
              ? { agentNotes: res.agentNotes }
              : {}),
          },
          res.reason,
        );
        await ctx.audit.flush(`Proposed Stand refresh for ${doc.slug}.`);
        modelSuggestionsCreated++;
        continue;
      } catch {
        // Fall through to agent task on model failure.
      }
    }
    await ensureUpkeepTask(
      `upkeep:stand:${doc.id}`,
      `Stand von „${doc.title}“ aktualisieren`,
      `- Seite \`${doc.slug}\` hat neue Verlauf-Einträge seit dem letzten Stand.\n- Lies \`doc.get ${doc.slug}\` und reiche einen kurzen Stand-Vorschlag per \`doc.update\` ein.`,
      ownerId,
      doc.projectId,
    );
  }

  for (const slugItem of agentNotesDrift.slice(0, 5)) {
    const doc = docBySlug.get(slugItem);
    if (!doc) continue;
    const ownerId = await docEffectiveOwnerId(ctx, doc);
    await ensureUpkeepTask(
      `upkeep:drift:${doc.id}`,
      `Stand und Agenten-Notizen von „${doc.title}“ abgleichen`,
      `- Seite \`${doc.slug}\`: Stand und Agenten-Notizen weichen voneinander ab.\n- Lies \`doc.get ${doc.slug}\` und schlage eine abgestimmte Fassung per \`doc.update\` vor.`,
      ownerId,
      doc.projectId,
    );
  }

  for (const pair of nearDuplicates.slice(0, 3)) {
    const docA = docBySlug.get(pair.a);
    const docB = docBySlug.get(pair.b);
    if (!docA || !docB) continue;
    const ownerId = await docEffectiveOwnerId(ctx, docA);
    if (canCallModel() && assistant && !(await hasOpenDocSuggestion(docA.id))) {
      try {
        const res = await assistant.proposeMerge({
          primary: {
            slug: docA.slug,
            title: docA.title,
            standMd: docA.standMd,
            agentNotes: docA.agentNotes,
            bodyMd: docA.bodyMd,
          },
          secondary: {
            slug: docB.slug,
            title: docB.title,
            standMd: docB.standMd,
            agentNotes: docB.agentNotes,
            bodyMd: docB.bodyMd,
          },
          standMaxChars: settings.standMaxChars,
          agentNotesMaxChars: settings.agentNotesMaxChars,
        });
        await recordUsage("merge_proposal", res.usage, docA.id);
        await createDocSuggestion(
          ctx,
          docA,
          {
            standMd: res.standMd,
            ...(res.agentNotes !== undefined &&
            res.agentNotes !== docA.agentNotes
              ? { agentNotes: res.agentNotes }
              : {}),
          },
          res.reason,
        );
        await ctx.audit.flush(
          `Proposed merge of ${docB.slug} into ${docA.slug}.`,
        );
        modelSuggestionsCreated++;
        continue;
      } catch {
        // Fall through to agent task on model failure.
      }
    }
    await ensureUpkeepTask(
      `upkeep:dup:${docA.id}:${docB.id}`,
      `Doppelte Seiten „${docA.title}“ / „${docB.title}“ prüfen`,
      `- Ähnliche Seiten: \`${docA.slug}\` und \`${docB.slug}\`.\n- Inhalt prüfen und Zusammenführung als Stand-Vorschlag einreichen.`,
      ownerId,
      docA.projectId ?? docB.projectId,
    );
  }

  // 6. One Daily German Digest per Person in Inbox (at most 15 lines, routed through visibility seam).
  const humans = await ctx.db
    .select()
    .from(s.actor)
    .where(and(eq(s.actor.kind, "human"), isNull(s.actor.disabledAt)));
  const ownerHuman =
    humans.find((h) => h.role === "owner") ?? humans[0] ?? null;

  for (const person of humans) {
    const [existingDigest] = await ctx.db
      .select({ id: s.memoryDigest.id })
      .from(s.memoryDigest)
      .where(
        and(
          eq(s.memoryDigest.actorId, person.id),
          eq(s.memoryDigest.dayBerlin, dayBerlin),
        ),
      )
      .limit(1);
    if (existingDigest) continue;

    const personVis = memoryVisibility(person);
    const [personSuggestions, personDrafts, personStaleDocs, personDormant] =
      await Promise.all([
        ctx.db
          .select({
            suggestion: s.docSuggestion,
            docSlug: s.doc.slug,
            docTitle: s.doc.title,
            authorHandle: s.actor.handle,
          })
          .from(s.docSuggestion)
          .innerJoin(s.doc, eq(s.doc.id, s.docSuggestion.docId))
          .innerJoin(s.actor, eq(s.actor.id, s.docSuggestion.authorId))
          .where(
            and(
              personVis.canSeeDoc(),
              eq(s.docSuggestion.recipientId, person.id),
              isNull(s.docSuggestion.resolvedAt),
              isNull(s.doc.archivedAt),
            ),
          )
          .orderBy(desc(s.docSuggestion.createdAt))
          .limit(15),
        ctx.db
          .select({
            doc: s.doc,
            authorHandle: s.actor.handle,
          })
          .from(s.doc)
          .innerJoin(s.actor, eq(s.actor.id, s.doc.createdBy))
          .where(
            and(
              personVis.canSeeDoc(),
              eq(s.doc.draft, true),
              isNull(s.doc.archivedAt),
            ),
          )
          .orderBy(desc(s.doc.createdAt))
          .limit(20),
        ctx.db
          .select()
          .from(s.doc)
          .where(
            and(
              personVis.canSeeDoc(),
              isNotNull(s.doc.staleFlaggedAt),
              isNull(s.doc.fadedAt),
              isNull(s.doc.archivedAt),
              eq(s.doc.draft, false),
            ),
          )
          .limit(20),
        dormantProjects.length
          ? ctx.db
              .select()
              .from(s.project)
              .where(
                and(
                  personVis.canSeeProject(),
                  inArray(s.project.slug, dormantProjects),
                ),
              )
          : Promise.resolve([]),
      ]);

    const lines: s.MemoryDigestLine[] = [];
    const pushLine = (line: Omit<s.MemoryDigestLine, "id">) => {
      if (lines.length >= 15) return;
      lines.push({ ...line, id: `${line.kind}:${line.actionId}` });
    };

    for (const row of personSuggestions) {
      pushLine({
        kind: "doc_suggestion",
        label: `Vorschlag für „${row.docTitle}“ von @${row.authorHandle} übernehmen?`,
        ref: row.docSlug,
        actionId: row.suggestion.id,
      });
    }

    for (const { doc, authorHandle } of personDrafts) {
      const targetOwner = doc.ownerId ?? ownerHuman?.id;
      if (targetOwner !== person.id) continue;
      pushLine({
        kind: "doc_draft",
        label: `Neuer Entwurf „${doc.title}“ von @${authorHandle} — freigeben?`,
        ref: doc.slug,
        actionId: doc.slug,
      });
    }

    for (const doc of personStaleDocs) {
      const targetOwner = doc.ownerId ?? ownerHuman?.id;
      if (targetOwner !== person.id) continue;
      const ageDays = Math.max(
        1,
        Math.floor(
          (ctx.now.getTime() - Date.parse(docFreshnessAnchor(doc))) /
            86_400_000,
        ),
      );
      pushLine({
        kind: "stale_doc",
        label: `Stimmt „${doc.title}“ noch? (zuletzt geprüft vor ${ageDays} Tagen)`,
        ref: doc.slug,
        actionId: doc.slug,
      });
    }

    if (person.id === ownerHuman?.id) {
      for (const proj of personDormant) {
        pushLine({
          kind: "dormant_project",
          label: `Projekt „${proj.name}“ ruht (${settings.projectDormantDays} Tage ohne Aktivität).`,
          ref: proj.slug,
          actionId: proj.slug,
        });
      }
      if (agentNotesDrift.length > 0) {
        pushLine({
          kind: "lint",
          label: `Stand & Agenten-Notizen weichen ab: „${agentNotesDrift[0]}“.`,
          ref: agentNotesDrift[0],
          actionId: `drift:${agentNotesDrift[0]}`,
        });
      }
      if (brokenRows.length > 0) {
        pushLine({
          kind: "lint",
          label: `${brokenRows.length} defekte Wiki-Links (z. B. in „${brokenRows[0].doc}“ → [[${brokenRows[0].target}]]).`,
          ref: brokenRows[0].doc,
          actionId: `broken:${brokenRows[0].doc}`,
        });
      }
      if (oversized.length > 0) {
        pushLine({
          kind: "lint",
          label: `Sehr lange Seite prüfen: „${oversized[0]}“.`,
          ref: oversized[0],
          actionId: `oversized:${oversized[0]}`,
        });
      }
    }

    if (lines.length === 0) continue;

    const summaryText = lines.map((l) => `• ${l.label}`).join("\n");
    const digest = await ctx.audit.insert("memory_digest", {
      actorId: person.id,
      dayBerlin,
      lines,
      summaryText,
    });
    await ctx.audit.insert("inbox_item", {
      actorId: person.id,
      kind: "memory_digest",
      memoryDigestId: digest.id,
      title: `Gedächtnis-Übersicht (${lines.length} ${lines.length === 1 ? "Punkt" : "Punkte"})`,
    });
    await ctx.audit.flush(`Created daily memory digest for @${person.handle}.`);
    digestsCreated++;
  }

  const summary = {
    dormantProjects,
    staleFlagged,
    fadedPages,
    expiredDrafts,
    expiredSuggestions,
    lint: {
      staleStand,
      agentNotesDrift,
      nearDuplicates,
      brokenLinks: brokenRows,
      orphans,
      oversized,
    },
    modelSuggestionsCreated,
    modelCostCents,
    modelBudget: budget,
    upkeepTasksCreated,
    digestsCreated,
  };

  if (priorRun) {
    await ctx.db
      .update(s.memoryUpkeepRun)
      .set({ ranAt: nowIso, summary })
      .where(eq(s.memoryUpkeepRun.id, priorRun.id));
  } else {
    await ctx.db.insert(s.memoryUpkeepRun).values({
      dayBerlin,
      ranAt: nowIso,
      summary,
    });
  }

  return { skipped: false, dayBerlin, ...summary };
}

const docUpkeep = defineOp({
  name: "doc.upkeep",
  summary:
    "Run wiki upkeep (dormancy, staleness, lint, budgeted model suggestions or agent fallback, daily digest).",
  kind: "write",
  input: z.strictObject({
    force: z
      .boolean()
      .optional()
      .describe("Run again even if today's pass already ran."),
    adoptPlaybook: slug
      .optional()
      .describe(
        "Propose converting an existing free-text how-to page into a structured playbook suggestion.",
      ),
  }),
  async handler(ctx, { force, adoptPlaybook }) {
    return runMemoryUpkeep(ctx, {
      scheduled: false,
      force: !!force,
      adoptPlaybook,
    });
  },
});

// ---- Batch knowledge & meeting intake under review (up to 1000 items) ----

const importFactSchema = z.strictObject({
  page: z
    .string()
    .trim()
    .min(1)
    .max(140)
    .optional()
    .describe("Target page slug or proposed title (digest reader field)."),
  doc: slug.optional().describe("Target page slug if known."),
  title: title.max(140).optional().describe("Existing or proposed page title."),
  project: projectRef.optional().describe("Optional project slug."),
  entityType: z.string().trim().max(40).optional(),
  kind: z
    .string()
    .trim()
    .max(40)
    .optional()
    .describe(
      "Entry kind (note, decision, learning, correction; other labels map cleanly).",
    ),
  text: z.string().trim().min(1).max(1500).describe("Candidate fact text."),
  source: z
    .string()
    .trim()
    .min(1)
    .max(200)
    .describe("Origin of the fact (thread ID, transcript, meeting, link)."),
  sourceRef: z.string().trim().max(300).optional(),
  date: z
    .string()
    .trim()
    .max(64)
    .optional()
    .describe("YYYY-MM-DD or ISO timestamp (digest reader field)."),
  at: datetime.optional().describe("ISO timestamp of the fact."),
  quote: z
    .string()
    .trim()
    .max(500)
    .optional()
    .describe("Verbatim supporting quote."),
  saidBy: z.string().trim().max(120).optional().describe("Speaker/author."),
  said_by: z.string().trim().max(120).optional().describe("Alias for saidBy."),
  status: z
    .string()
    .trim()
    .max(40)
    .optional()
    .describe("Candidate status label."),
  confidence: z
    .number()
    .min(0)
    .max(1)
    .describe("Extraction confidence between 0 and 1."),
  standMd: z.string().max(1800).optional(),
  agentNotes: z.string().max(4000).optional(),
});

const importStandSuggestionSchema = z.strictObject({
  page: z.string().trim().min(1).max(140).optional(),
  doc: slug.optional(),
  title: title.max(140).optional(),
  standMd: z.string().max(1800).optional(),
  agentNotes: z.string().max(4000).optional(),
  reason: z.string().trim().max(300).optional(),
});

const importTaskSchema = z.strictObject({
  title: title.max(120),
  body: z.string().max(800).optional(),
  project: projectRef.optional(),
  assignee: actorRef.nullable().optional(),
  weight: z.enum(s.weight.enumValues).optional(),
  dueOn: date.optional(),
  quote: z.string().trim().max(500).optional(),
});

function normalizeEntryKind(
  raw?: string,
): (typeof s.docEntryKind.enumValues)[number] {
  if (!raw) return "note";
  const k = raw.toLowerCase();
  if (k === "decision" || k === "entscheidung") return "decision";
  if (k === "learning" || k === "erkenntnis" || k === "lesson")
    return "learning";
  if (k === "correction" || k === "korrektur") return "correction";
  return "note";
}

function normalizeFactTimestamp(
  at?: string,
  rawDate?: string,
  fallback?: string,
): string {
  if (at) return at;
  if (rawDate) {
    if (/^\d{4}-\d{2}-\d{2}$/.test(rawDate)) return `${rawDate}T12:00:00.000Z`;
    const parsed = Date.parse(rawDate);
    if (Number.isFinite(parsed)) return new Date(parsed).toISOString();
  }
  return fallback ?? new Date().toISOString();
}

function normalizeMatchKey(str: string) {
  return str
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

class ImportPreview extends Error {
  constructor(readonly result: Record<string, unknown>) {
    super("Import preview");
  }
}

async function applyMemoryImport(
  ctx: RunContext,
  input: {
    label: string;
    sourceId?: string;
    minConfidence: number;
    items: Array<z.output<typeof importFactSchema>>;
    standSuggestions: Array<z.output<typeof importStandSuggestionSchema>>;
    tasks: Array<z.output<typeof importTaskSchema>>;
  },
) {
  const vis = memoryVisibility(ctx.actor);
  const now = stamp(ctx);
  const stats: s.MemoryImportStats = {
    total: input.items.length,
    filed: 0,
    droppedDuplicates: 0,
    lowConfidence: 0,
    draftPages: 0,
    matchedPages: 0,
    standSuggestions: 0,
    draftTasks: 0,
  };
  const sidecar: s.MemoryImportSidecarItem[] = [];
  const batchRow = await ctx.audit.insert("memory_import", {
    actorId: ctx.actor.id,
    label: input.label,
    sourceId: input.sourceId ?? null,
    stats,
    sidecar,
  });

  // Preload visible docs & existing entry fingerprints so 500-1000 item batches run in < 1s.
  const allVisibleDocs = await ctx.db
    .select()
    .from(s.doc)
    .where(and(vis.canSeeDoc(), isNull(s.doc.archivedAt)));

  const docBySlug = new Map<string, typeof s.doc.$inferSelect>();
  const docByNormTitle = new Map<string, typeof s.doc.$inferSelect>();
  for (const d of allVisibleDocs) {
    docBySlug.set(d.slug.toLowerCase(), d);
    docByNormTitle.set(normalizeMatchKey(d.title), d);
    for (const a of d.aliases ?? []) {
      docBySlug.set(a.toLowerCase(), d);
      docByNormTitle.set(normalizeMatchKey(a), d);
    }
  }

  const existingEntries = allVisibleDocs.length
    ? await ctx.db
        .select({ docId: s.docEntry.docId, text: s.docEntry.text })
        .from(s.docEntry)
        .where(
          and(
            inArray(
              s.docEntry.docId,
              allVisibleDocs.map((d) => d.id),
            ),
            ne(s.docEntry.reviewState, "rejected"),
          ),
        )
    : [];
  const existingKeys = new Set<string>(
    existingEntries.map((e) => `${e.docId}::${normalizeMatchKey(e.text)}`),
  );

  const projectCache = new Map<string, typeof s.project.$inferSelect>();
  const resolveProject = async (ref?: string) => {
    if (!ref) return null;
    const hit = projectCache.get(ref);
    if (hit) return hit;
    const proj = await getProject(ctx, ref);
    projectCache.set(ref, proj);
    return proj;
  };

  const matchedDocIds = new Set<string>();
  const touchedDocIds = new Set<string>();
  const pageReports = new Map<
    string,
    { slug: string; title: string; draft: boolean; entries: number }
  >();

  const findOrCreateTarget = async (spec: {
    doc?: string;
    page?: string;
    title?: string;
    project?: string;
    entityType?: string;
    standMd?: string;
    agentNotes?: string;
  }) => {
    const slugKey = (spec.doc ?? spec.page)?.toLowerCase();
    if (slugKey && docBySlug.has(slugKey))
      return docBySlug.get(slugKey) ?? null;

    const titleRaw = spec.title ?? spec.page ?? spec.doc;
    if (!titleRaw) validation("Each import item needs page, doc, or title.");

    const norm = normalizeMatchKey(titleRaw);
    if (docByNormTitle.has(norm)) return docByNormTitle.get(norm) ?? null;

    // Fallback to pg_trgm duplicate check only when no explicit distinct slug was given.
    if (!slugKey || !/^[a-z0-9][a-z0-9-]*$/.test(slugKey)) {
      const dup = await findDuplicateDoc(ctx, {
        title: titleRaw,
        standMd: spec.standMd,
      });
      if (dup) {
        const hit = docBySlug.get(dup.slug.toLowerCase());
        if (hit) {
          docByNormTitle.set(norm, hit);
          return hit;
        }
      }
    }

    const project = await resolveProject(spec.project);
    const docSlug = await freeDocSlug(
      ctx,
      slugKey && /^[a-z0-9][a-z0-9-]*$/.test(slugKey) ? slugKey : titleRaw,
    );
    const ownerId =
      ctx.actor.kind === "agent" && ctx.actor.ownerId
        ? ctx.actor.ownerId
        : ctx.actor.id;
    const created = await ctx.audit.insert("doc", {
      slug: docSlug,
      title: titleRaw,
      kind: "entity",
      entityType: spec.entityType ?? null,
      projectId: project?.id ?? null,
      ownerId,
      draft: true,
      standMd: spec.standMd ?? null,
      standUpdatedAt: spec.standMd ? now : null,
      standUpdatedBy: spec.standMd ? ctx.actor.id : null,
      agentNotes: spec.agentNotes ?? null,
      agentNotesUpdatedAt: spec.agentNotes ? now : null,
      agentNotesUpdatedBy: spec.agentNotes ? ctx.actor.id : null,
      bodyMd: "",
      importId: batchRow.id,
      createdBy: ctx.actor.id,
      updatedBy: ctx.actor.id,
      updatedAt: now,
    });
    await ctx.audit.insert("doc_version", {
      docId: created.id,
      title: created.title,
      standMd: created.standMd,
      agentNotes: created.agentNotes,
      bodyMd: created.bodyMd,
      actorId: ctx.actor.id,
      at: now,
    });
    docBySlug.set(created.slug.toLowerCase(), created);
    docByNormTitle.set(norm, created);
    stats.draftPages++;
    return created;
  };

  // Optional server-side sorting of unsorted candidates (missing page/doc/title) when model & budget are available.
  const unsortedIndexes = input.items
    .map((item, idx) =>
      item.confidence >= input.minConfidence &&
      !item.doc &&
      !item.page &&
      !item.title
        ? idx
        : -1,
    )
    .filter((i) => i >= 0);
  if (unsortedIndexes.length > 0) {
    const settings = await getMemorySettings(ctx);
    const assistant =
      ctx.memoryAssistant !== undefined
        ? ctx.memoryAssistant
        : createMemoryAssistant(process.env);
    const budget = await getMonthlyModelBudget(ctx, settings);
    if (assistant && !budget.exhausted) {
      const sorted = await assistant.sortIntakeCandidates({
        existingPages: allVisibleDocs.slice(0, 80).map((d) => ({
          slug: d.slug,
          title: d.title,
          aliases: d.aliases ?? [],
          entityType: d.entityType,
        })),
        candidates: unsortedIndexes.slice(0, 50).map((idx) => ({
          index: idx,
          page: input.items[idx].page,
          text: input.items[idx].text,
          source: input.items[idx].source,
        })),
      });
      await ctx.db.insert(s.memoryModelUsage).values({
        monthBerlin: berlinDay(ctx.now).slice(0, 7),
        job: "intake_sort",
        model: sorted.usage.model,
        inputTokens: sorted.usage.inputTokens,
        outputTokens: sorted.usage.outputTokens,
        costCents: sorted.usage.costCents,
      });
      for (const a of sorted.assignments) {
        const item = input.items[a.index];
        if (!item) continue;
        if (a.slug) item.doc = a.slug;
        else if (a.proposedTitle) item.title = a.proposedTitle;
      }
    }
  }

  for (const item of input.items) {
    if (item.confidence < input.minConfidence) {
      stats.lowConfidence++;
      sidecar.push({
        doc: item.doc ?? item.page,
        title: item.title ?? item.page,
        text: item.text,
        source: item.source,
        at: item.at ?? item.date,
        confidence: item.confidence,
        reason: `Below confidence threshold (${item.confidence} < ${input.minConfidence})`,
      });
      continue;
    }
    checkAgentMemorySafety(ctx, item.text, "verlauf");
    checkAgentMemorySafety(ctx, item.standMd, "stand");
    checkAgentMemorySafety(ctx, item.agentNotes, "agentNotes");

    const target = await findOrCreateTarget(item);
    if (!target) continue;
    if (!target.importId || target.importId !== batchRow.id) {
      matchedDocIds.add(target.id);
    }

    const dedupeKey = `${target.id}::${normalizeMatchKey(item.text)}`;
    if (existingKeys.has(dedupeKey)) {
      stats.droppedDuplicates++;
      continue;
    }

    existingKeys.add(dedupeKey);
    await ctx.audit.insert("doc_entry", {
      docId: target.id,
      at: normalizeFactTimestamp(item.at, item.date, now),
      kind: normalizeEntryKind(item.kind),
      text: item.text,
      source: item.source,
      sourceRef: item.sourceRef ?? null,
      quote: item.quote ?? null,
      saidBy: item.saidBy ?? item.said_by ?? null,
      status: item.status ?? null,
      confidence: item.confidence,
      reviewState: "pending",
      importId: batchRow.id,
      actorId: ctx.actor.id,
    });
    stats.filed++;
    touchedDocIds.add(target.id);
    const prev = pageReports.get(target.slug);
    pageReports.set(target.slug, {
      slug: target.slug,
      title: target.title,
      draft: target.draft,
      entries: (prev?.entries ?? 0) + 1,
    });
  }

  // Stage Stand/agentNotes suggestions belonging to this import batch.
  for (const prop of input.standSuggestions) {
    if (!prop.standMd && !prop.agentNotes) continue;
    const target = await findOrCreateTarget({
      doc: prop.doc,
      page: prop.page,
      title: prop.title,
    });
    if (!target) continue;
    await createDocSuggestion(
      ctx,
      target,
      {
        ...(prop.standMd !== undefined ? { standMd: prop.standMd } : {}),
        ...(prop.agentNotes !== undefined
          ? { agentNotes: prop.agentNotes }
          : {}),
      },
      prop.reason ?? `Import: ${input.label}`,
      batchRow.id,
    );
    stats.standSuggestions = (stats.standSuggestions ?? 0) + 1;
  }

  // Stage proposed draft tasks (e.g. from meeting transcript intake).
  const createdTaskNums: number[] = [];
  for (const t of input.tasks) {
    const task = await createTask(
      ctx,
      {
        title: t.title,
        body: t.body ?? (t.quote ? `„${t.quote}“` : undefined),
        project: t.project,
        assignee: t.assignee,
        weight: t.weight ?? "easy",
        dueOn: t.dueOn,
        status: "draft",
      },
      input.sourceId ? { id: input.sourceId, draft: true } : undefined,
    );
    await ctx.audit.update("task", task, { importId: batchRow.id });
    createdTaskNums.push(task.num);
    stats.draftTasks = (stats.draftTasks ?? 0) + 1;
  }

  // Mark linked meeting source as processed by this import batch.
  if (input.sourceId) {
    const [src] = await ctx.db
      .select()
      .from(s.source)
      .where(eq(s.source.id, input.sourceId))
      .limit(1);
    if (src) {
      await ctx.audit.update("source", src, {
        status: "ready",
        meta: {
          ...(src.meta ?? {}),
          awaitingIntake: false,
          importId: batchRow.id,
        },
      });
    }
  }

  stats.matchedPages = matchedDocIds.size;
  await ctx.audit.update("memory_import", batchRow, { stats, sidecar });
  for (const docId of touchedDocIds) await syncDocLinks(ctx, docId);

  return {
    importId: batchRow.id,
    label: input.label,
    sourceId: input.sourceId ?? null,
    stats,
    sidecarCount: sidecar.length,
    pages: [...pageReports.values()],
    tasks: createdTaskNums,
  };
}

const docImport = defineOp({
  name: "doc.import",
  summary:
    "Import a batch of candidate facts (and optional Stand suggestions / draft tasks from meetings) for page-by-page review.",
  kind: "write",
  input: z.strictObject({
    label: z
      .string()
      .trim()
      .min(1)
      .max(120)
      .describe("Short label for this import batch or meeting."),
    sourceId: recordId
      .optional()
      .describe(
        "Optional source UUID (e.g. meeting transcript from source.ingest).",
      ),
    dryRun: z
      .boolean()
      .optional()
      .describe("Preview matching and dedupe without saving."),
    minConfidence: z
      .number()
      .min(0)
      .max(1)
      .optional()
      .describe(
        "Facts below this confidence go to the sidecar only (default 0.7).",
      ),
    items: z
      .array(importFactSchema)
      .max(1000)
      .default([])
      .describe(
        "Up to 1000 candidate facts to match, dedupe and stage for review.",
      ),
    standSuggestions: z
      .array(importStandSuggestionSchema)
      .max(50)
      .optional()
      .describe(
        "Optional Stand / agentNotes proposals to review with this batch.",
      ),
    tasks: z
      .array(importTaskSchema)
      .max(50)
      .optional()
      .describe("Optional proposed draft tasks (e.g. from a meeting)."),
  }),
  async handler(ctx, input) {
    const items = input.items ?? [];
    const standSuggestions = input.standSuggestions ?? [];
    const tasks = input.tasks ?? [];
    if (!items.length && !standSuggestions.length && !tasks.length) {
      validation(
        "Supply at least one fact in items, standSuggestions, or tasks.",
      );
    }
    const minConfidence = input.minConfidence ?? 0.7;
    if (input.dryRun) {
      try {
        await ctx.db.transaction(async (db) => {
          const audit = new Audit(db, {
            actorId: ctx.actor.id,
            via: ctx.via,
            at: stamp(ctx),
            op: "doc.import",
          });
          throw new ImportPreview(
            await applyMemoryImport(
              { ...ctx, db, audit },
              {
                label: input.label,
                sourceId: input.sourceId,
                minConfidence,
                items,
                standSuggestions,
                tasks,
              },
            ),
          );
        });
      } catch (error) {
        if (error instanceof ImportPreview) {
          return { dryRun: true, ...error.result, eventId: null };
        }
        throw error;
      }
      throw new Error("Missing import preview result.");
    }
    const result = await applyMemoryImport(ctx, {
      label: input.label,
      sourceId: input.sourceId,
      minConfidence,
      items,
      standSuggestions,
      tasks,
    });
    const ev = await ctx.audit.flush(
      `Imported knowledge batch "${input.label}".`,
    );
    if (ev) {
      await ctx.db
        .update(s.memoryImport)
        .set({ eventId: ev.id })
        .where(eq(s.memoryImport.id, result.importId));
    }
    return { dryRun: false, ...result, eventId: ev?.id ?? null };
  },
});

const docImportList = defineOp({
  name: "doc.import_list",
  summary:
    "List knowledge import batches and their pending items grouped by page.",
  kind: "read",
  input: z.strictObject({
    importId: recordId
      .optional()
      .describe("Inspect one specific import batch."),
    includeReverted: z.boolean().optional(),
    limit,
  }),
  async handler(ctx, { importId, includeReverted, limit }) {
    const vis = memoryVisibility(ctx.actor);
    const batches = await ctx.db
      .select({
        id: s.memoryImport.id,
        createdAt: s.memoryImport.createdAt,
        label: s.memoryImport.label,
        sourceId: s.memoryImport.sourceId,
        actor: s.actor.handle,
        eventId: s.memoryImport.eventId,
        stats: s.memoryImport.stats,
        sidecar: s.memoryImport.sidecar,
        revertedAt: s.memoryImport.revertedAt,
      })
      .from(s.memoryImport)
      .innerJoin(s.actor, eq(s.actor.id, s.memoryImport.actorId))
      .where(
        and(
          importId ? eq(s.memoryImport.id, importId) : undefined,
          includeReverted ? undefined : isNull(s.memoryImport.revertedAt),
        ),
      )
      .orderBy(desc(s.memoryImport.createdAt))
      .limit(limit ?? 20);

    if (!batches.length) return [];
    const batchIds = batches.map((b) => b.id);
    const [entries, suggestions, batchTasks] = await Promise.all([
      ctx.db
        .select({
          id: s.docEntry.id,
          importId: s.docEntry.importId,
          docId: s.doc.id,
          docSlug: s.doc.slug,
          docTitle: s.doc.title,
          docDraft: s.doc.draft,
          docStandMd: s.doc.standMd,
          at: s.docEntry.at,
          kind: s.docEntry.kind,
          text: s.docEntry.text,
          source: s.docEntry.source,
          sourceRef: s.docEntry.sourceRef,
          quote: s.docEntry.quote,
          saidBy: s.docEntry.saidBy,
          status: s.docEntry.status,
          confidence: s.docEntry.confidence,
          reviewState: s.docEntry.reviewState,
        })
        .from(s.docEntry)
        .innerJoin(s.doc, eq(s.doc.id, s.docEntry.docId))
        .where(and(inArray(s.docEntry.importId, batchIds), vis.canSeeDoc()))
        .orderBy(s.doc.title, desc(s.docEntry.at)),
      ctx.db
        .select({
          id: s.docSuggestion.id,
          importId: s.docSuggestion.importId,
          docSlug: s.doc.slug,
          docTitle: s.doc.title,
          standMd: s.docSuggestion.standMd,
          agentNotes: s.docSuggestion.agentNotes,
          reason: s.docSuggestion.reason,
          resolvedAt: s.docSuggestion.resolvedAt,
          resolution: s.docSuggestion.resolution,
        })
        .from(s.docSuggestion)
        .innerJoin(s.doc, eq(s.doc.id, s.docSuggestion.docId))
        .where(
          and(inArray(s.docSuggestion.importId, batchIds), vis.canSeeDoc()),
        ),
      ctx.db
        .select({
          id: s.task.id,
          importId: s.task.importId,
          num: s.task.num,
          title: s.task.title,
          status: s.task.status,
          project: s.project.slug,
        })
        .from(s.task)
        .leftJoin(s.project, eq(s.project.id, s.task.projectId))
        .where(and(inArray(s.task.importId, batchIds), vis.canSeeTask())),
    ]);

    return batches.map((batch) => {
      const batchEntries = entries.filter((e) => e.importId === batch.id);
      const batchSugs = suggestions.filter((sg) => sg.importId === batch.id);
      const tasksForBatch = batchTasks.filter((t) => t.importId === batch.id);
      const byPage = new Map<
        string,
        {
          slug: string;
          title: string;
          draft: boolean;
          standMd: string | null;
          pendingCount: number;
          entries: typeof batchEntries;
          suggestions: typeof batchSugs;
        }
      >();
      for (const e of batchEntries) {
        const cur = byPage.get(e.docSlug) ?? {
          slug: e.docSlug,
          title: e.docTitle,
          draft: e.docDraft,
          standMd: e.docStandMd,
          pendingCount: 0,
          entries: [],
          suggestions: [],
        };
        if (e.reviewState === "pending") cur.pendingCount++;
        cur.entries.push(e);
        byPage.set(e.docSlug, cur);
      }
      for (const sg of batchSugs) {
        const cur = byPage.get(sg.docSlug) ?? {
          slug: sg.docSlug,
          title: sg.docTitle,
          draft: false,
          standMd: null,
          pendingCount: 0,
          entries: [],
          suggestions: [],
        };
        if (!sg.resolvedAt) cur.pendingCount++;
        cur.suggestions.push(sg);
        byPage.set(sg.docSlug, cur);
      }
      return {
        ...batch,
        pendingTotal:
          batchEntries.filter((e) => e.reviewState === "pending").length +
          batchSugs.filter((sg) => !sg.resolvedAt).length,
        pages: [...byPage.values()],
        tasks: tasksForBatch,
      };
    });
  },
});

const docImportReview = defineOp({
  name: "doc.import_review",
  summary:
    "Review imported facts page by page: accept all, reject all, or edit one entry.",
  kind: "write",
  input: z.strictObject({
    importId: recordId.describe("Import batch UUID."),
    doc: slug.describe("Page slug being reviewed."),
    decision: z
      .enum(["accept_all", "reject_all", "accept", "reject", "edit"])
      .describe("Review action."),
    entryId: recordId
      .optional()
      .describe("Required for accept, reject, or edit of a single entry."),
    text: z
      .string()
      .trim()
      .min(1)
      .max(1500)
      .optional()
      .describe("Edited text when decision is edit."),
  }),
  async handler(ctx, { importId, doc: docSlug, decision, entryId, text }) {
    human(ctx);
    const [batch] = await ctx.db
      .select()
      .from(s.memoryImport)
      .where(eq(s.memoryImport.id, importId))
      .limit(1);
    const foundBatch = found(batch, "Import batch");
    if (foundBatch.revertedAt)
      conflict("This import batch has already been reverted.");
    const doc = await getDoc(ctx, docSlug);
    const now = stamp(ctx);

    if (decision === "accept_all" || decision === "reject_all") {
      const pending = await ctx.db
        .select()
        .from(s.docEntry)
        .where(
          and(
            eq(s.docEntry.importId, importId),
            eq(s.docEntry.docId, doc.id),
            eq(s.docEntry.reviewState, "pending"),
          ),
        );
      const nextState = decision === "accept_all" ? "accepted" : "rejected";
      for (const entry of pending) {
        await ctx.audit.update("doc_entry", entry, {
          reviewState: nextState,
          reviewedBy: ctx.actor.id,
          reviewedAt: now,
        });
      }
      if (decision === "accept_all" && doc.draft) {
        await ctx.audit.update("doc", doc, {
          draft: false,
          verifiedAt: now,
          verifiedBy: ctx.actor.id,
          ownerId: doc.ownerId ?? ctx.actor.id,
        });
      } else if (
        decision === "reject_all" &&
        doc.draft &&
        doc.importId === importId
      ) {
        await ctx.audit.update("doc", doc, { archivedAt: now });
      }
      await syncDocLinks(ctx, doc.id);
      return {
        importId,
        doc: doc.slug,
        decision,
        updated: pending.length,
      };
    }

    if (!entryId)
      validation("Pass entryId for single-entry accept, reject, or edit.");
    const [entry] = await ctx.db
      .select()
      .from(s.docEntry)
      .where(
        and(
          eq(s.docEntry.id, entryId),
          eq(s.docEntry.importId, importId),
          eq(s.docEntry.docId, doc.id),
        ),
      )
      .limit(1);
    const foundEntry = found(entry, "Imported entry");
    if (decision === "edit" && !text)
      validation("Pass text when decision is edit.");

    const nextState = decision === "reject" ? "rejected" : "accepted";
    await ctx.audit.update("doc_entry", foundEntry, {
      reviewState: nextState,
      reviewedBy: ctx.actor.id,
      reviewedAt: now,
      ...(decision === "edit" && text ? { text } : {}),
    });
    if (nextState === "accepted" && doc.draft) {
      await ctx.audit.update("doc", doc, {
        draft: false,
        verifiedAt: now,
        verifiedBy: ctx.actor.id,
        ownerId: doc.ownerId ?? ctx.actor.id,
      });
    }
    await syncDocLinks(ctx, doc.id);
    return { importId, doc: doc.slug, decision, entryId: foundEntry.id };
  },
});

const docImportRevert = defineOp({
  name: "doc.import_revert",
  summary: "Revert an entire knowledge import batch in one audited step.",
  kind: "destructive",
  positional: ["importId"],
  input: z.strictObject({
    importId: recordId.describe("Import batch UUID to revert."),
  }),
  async handler(ctx, { importId }) {
    human(ctx);
    const [batch] = await ctx.db
      .select()
      .from(s.memoryImport)
      .where(eq(s.memoryImport.id, importId))
      .limit(1);
    const foundBatch = found(batch, "Import batch");
    if (foundBatch.revertedAt)
      conflict("This import batch has already been reverted.");
    if (ctx.actor.role !== "owner" && foundBatch.actorId !== ctx.actor.id) {
      forbidden("Only the importer or workspace owner can revert an import.");
    }

    const now = stamp(ctx);
    const entries = await ctx.db
      .select()
      .from(s.docEntry)
      .where(eq(s.docEntry.importId, importId));
    const affectedDocIds = new Set<string>();
    for (const entry of entries) {
      affectedDocIds.add(entry.docId);
      await ctx.audit.remove("doc_entry", entry);
    }

    const suggestions = await ctx.db
      .select()
      .from(s.docSuggestion)
      .where(eq(s.docSuggestion.importId, importId));
    let dismissedSuggestions = 0;
    for (const sg of suggestions) {
      if (!sg.resolvedAt) {
        await ctx.audit.update("doc_suggestion", sg, {
          resolvedAt: now,
          resolvedBy: ctx.actor.id,
          resolution: "dismissed",
        });
        dismissedSuggestions++;
      }
    }

    const batchTasks = await ctx.db
      .select()
      .from(s.task)
      .where(eq(s.task.importId, importId));
    let trashedTasks = 0;
    for (const t of batchTasks) {
      if (t.status !== "trash") {
        await ctx.audit.update("task", t, {
          status: "trash",
          trashedAt: now,
          updatedAt: now,
        });
        trashedTasks++;
      }
    }

    const createdDocs = await ctx.db
      .select()
      .from(s.doc)
      .where(eq(s.doc.importId, importId));
    let archivedDocs = 0;
    for (const doc of createdDocs) {
      affectedDocIds.delete(doc.id);
      if (!doc.archivedAt) {
        await ctx.audit.update("doc", doc, { archivedAt: now });
        archivedDocs++;
      }
    }

    await ctx.audit.update("memory_import", foundBatch, {
      revertedAt: now,
      revertedBy: ctx.actor.id,
    });
    for (const docId of affectedDocIds) await syncDocLinks(ctx, docId);

    return {
      importId,
      removedEntries: entries.length,
      archivedDocs,
      dismissedSuggestions,
      trashedTasks,
    };
  },
});

export const memoryOps = [
  docRemember,
  docVerify,
  docApprove,
  docReject,
  docRunPlaybook,
  docUpkeep,
  docSettingsGet,
  docSettingsSet,
  docImport,
  docImportList,
  docImportReview,
  docImportRevert,
  projectWake,
] as const;
