import {
  and,
  count,
  desc,
  eq,
  getTableColumns,
  inArray,
  isNull,
  lte,
  ne,
  sql,
} from "drizzle-orm";
import { z } from "zod";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { conflict, found, validation } from "../errors.ts";
import { isTimeOwner, timeOwner } from "../time/access.ts";
import { cents, clientRef, getClient } from "../time/master.ts";
import { defineOp, type RunContext } from "./define.ts";
import {
  actorRef,
  body,
  checkText,
  datetime,
  getActor,
  getDoc,
  getProject,
  getTask,
  limit,
  offset,
  projectRef,
  recordId,
  slug,
  stamp,
  taskRef,
  title,
  workspaceUrl,
} from "./fields.ts";
import { docPlaybookSchema } from "./memory.ts";
import {
  checkAgentDailyLimit,
  checkAgentMemorySafety,
  checkAgentNotesText,
  checkStandText,
  createDocSuggestion,
  findDuplicateDoc,
  getMemorySettings,
  isDocStale,
  requiresDocSuggestion,
  resolveDocBySlugOrAlias,
  rewriteLinksOnDocRename,
  rewriteLinksOnProjectRename,
  syncDocLinks,
  touchProjectActivity,
} from "./memory-core.ts";
import { memoryVisibility } from "./memory-visibility.ts";

type Project = typeof s.project.$inferSelect;
function publicProject<T extends Project>(project: T, money: boolean) {
  const { hourlyRateCents, ...values } = project;
  return { ...values, ...(money ? { hourlyRateCents } : {}) };
}
async function projectView(ctx: RunContext, project: Project) {
  const client = project.clientId
    ? await getClient(ctx, project.clientId)
    : null;
  return {
    ...publicProject(project, await isTimeOwner(ctx)),
    url: workspaceUrl(ctx, `/projekte/${project.slug}`),
    client: client && { id: client.id, name: client.name },
  };
}

import { renamePortfolioProject } from "./portfolio-evidence.ts";

const fields = {
  client: clientRef.nullable().optional(),
  billable: z
    .boolean()
    .optional()
    .describe("Default billable status for new time."),
  hourlyRateCents: cents
    .nullable()
    .optional()
    .describe("Project hourly billing rate in cents."),
  budgetMinutes: z
    .number()
    .int()
    .min(0)
    .max(2147483647)
    .nullable()
    .optional()
    .describe("Project time budget in minutes."),
  note: z.string().max(2000).nullable().optional().describe("Project note."),
  name: z.string().trim().min(1).max(120).describe("Project name."),
  tier: z.enum(s.tier.enumValues).describe("Project tier."),
  parent: projectRef.nullable().optional().describe("Parent project slug."),
  focus: z
    .enum(s.side.enumValues)
    .nullable()
    .optional()
    .describe("Current product focus."),
  color: z.string().max(32).nullable().optional().describe("Display color."),
  sort: z.number().int().optional().describe("Sort order."),
};

const list = defineOp({
  name: "project.list",
  summary: "List projects and their current focus.",
  kind: "read",
  input: z.strictObject({
    archived: z.boolean().optional().describe("Include archived projects."),
    dormant: z
      .boolean()
      .optional()
      .describe("Include dormant (ruhend) projects."),
    tier: fields.tier.optional(),
    limit,
  }),
  async handler(ctx, { archived, dormant, tier, limit }) {
    const rows = await ctx.db
      .select({
        ...getTableColumns(s.project),
        client: { id: s.client.id, name: s.client.name },
        open: {
          total: count(s.task.id),
          sales:
            sql<number>`count(${s.task.id}) filter (where ${s.task.side} = 'sales')`.mapWith(
              Number,
            ),
          produkt:
            sql<number>`count(${s.task.id}) filter (where ${s.task.side} = 'produkt')`.mapWith(
              Number,
            ),
        },
      })
      .from(s.project)
      .leftJoin(s.client, eq(s.client.id, s.project.clientId))
      .leftJoin(
        s.task,
        and(
          eq(s.task.projectId, s.project.id),
          inArray(s.task.status, ["backlog", "todo", "doing", "review"]),
        ),
      )
      .where(
        and(
          archived ? undefined : isNull(s.project.archivedAt),
          dormant || archived ? undefined : isNull(s.project.dormantAt),
          tier ? eq(s.project.tier, tier) : undefined,
        ),
      )
      .groupBy(s.project.id, s.client.id)
      .orderBy(s.project.sort, s.project.name)
      .limit(limit ?? 100);
    const money = await isTimeOwner(ctx);
    return rows.map((row) => publicProject(row, money));
  },
});
const get = defineOp({
  name: "project.get",
  summary: "Get a project by slug.",
  kind: "read",
  positional: ["slug"],
  input: z.strictObject({ slug: projectRef }),
  async handler(ctx, { slug }) {
    return projectView(ctx, await getProject(ctx, slug));
  },
});

async function validParent(
  ctx: RunContext,
  parent: string,
  child?: typeof s.project.$inferSelect,
) {
  const project = await getProject(ctx, parent);
  await validateProjectParent(ctx.db, project, child?.id);
  return project.id;
}

export async function validateProjectParent(
  db: Db,
  project: Pick<typeof s.project.$inferSelect, "id" | "parentId">,
  childId?: string,
) {
  if (project.parentId || project.id === childId)
    validation("Projects can nest one level.");
  if (childId) {
    const [descendant] = await db
      .select({ id: s.project.id })
      .from(s.project)
      .where(eq(s.project.parentId, childId))
      .limit(1);
    if (descendant)
      validation("Move the subprojects before nesting this project.");
  }
}
const create = defineOp({
  name: "project.create",
  summary: "Create a project.",
  kind: "write",
  positional: ["slug", "name"],
  input: z.strictObject({ slug, ...fields }),
  async handler(ctx, { parent, client, ...values }) {
    if (values.hourlyRateCents !== undefined) await timeOwner(ctx);
    if (values.focus && values.tier !== "produkt")
      validation("Only a product can have a focus.");
    const parentId = parent ? await validParent(ctx, parent) : null;
    const clientId = client ? (await getClient(ctx, client)).id : null;
    return projectView(
      ctx,
      await ctx.audit.insert("project", {
        ...values,
        parentId,
        clientId,
        lastActivityAt: stamp(ctx),
      }),
    );
  },
});
const update = defineOp({
  name: "project.update",
  summary: "Change project details.",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({
    ...fields,
    name: fields.name.optional(),
    tier: fields.tier.optional(),
    slug: projectRef,
    newSlug: slug.optional().describe("New project slug."),
  }),
  async handler(ctx, { slug, newSlug, parent, client, ...values }) {
    if (values.hourlyRateCents !== undefined) await timeOwner(ctx);
    const project = await getProject(ctx, slug);
    const tier = values.tier ?? project.tier;
    const focus = values.focus === undefined ? project.focus : values.focus;
    if (focus && tier !== "produkt")
      validation(
        "Only a product can have a focus.",
        "Clear the focus when changing the tier.",
      );
    if (tier !== project.tier) {
      const tasks = await ctx.db
        .select()
        .from(s.task)
        .where(eq(s.task.projectId, project.id));
      for (const task of tasks)
        await ctx.audit.update("task", task, {
          side: tier === "produkt" ? "produkt" : null,
          updatedAt: stamp(ctx),
        });
    }
    const parentId =
      parent === undefined
        ? undefined
        : parent
          ? await validParent(ctx, parent, project)
          : null;
    const clientId =
      client === undefined
        ? undefined
        : client
          ? (await getClient(ctx, client)).id
          : null;
    const updated = await ctx.audit.update("project", project, {
      ...values,
      clientId,
      slug: newSlug,
      parentId,
      focus,
      dormantAt: null,
      lastActivityAt: stamp(ctx),
    });
    if (newSlug && newSlug !== project.slug) {
      await renamePortfolioProject(ctx, project.slug, newSlug);
      await rewriteLinksOnProjectRename(ctx, project.id, project.slug, newSlug);
    }
    return projectView(ctx, updated);
  },
});
export async function setProjectStatus(
  ctx: RunContext,
  slug: string,
  text: string,
) {
  checkText(ctx, "status", text);
  const now = stamp(ctx);
  return ctx.audit.update("project", await getProject(ctx, slug), {
    statusText: text,
    statusAt: now,
    statusBy: ctx.actor.id,
    dormantAt: null,
    lastActivityAt: now,
  });
}
const status = defineOp({
  name: "project.status",
  summary: "Set a project's short status.",
  kind: "write",
  positional: ["slug", "text"],
  input: z.strictObject({
    slug: projectRef,
    text: body.describe("Current project status."),
  }),
  async handler(ctx, { slug, text }) {
    return projectView(ctx, await setProjectStatus(ctx, slug, text));
  },
});
const archive = defineOp({
  name: "project.archive",
  summary: "Archive a project.",
  kind: "destructive",
  positional: ["slug"],
  input: z.strictObject({ slug: projectRef }),
  async handler(ctx, { slug }) {
    const project = await getProject(ctx, slug);
    return projectView(
      ctx,
      project.archivedAt
        ? project
        : await ctx.audit.update("project", project, {
            archivedAt: stamp(ctx),
          }),
    );
  },
});

export const timelineFields = {
  title,
  body: body.nullable().optional(),
  kind: z.enum(s.timelineKind.enumValues).describe("Timeline entry kind."),
  level: z
    .union([z.literal(1), z.literal(2), z.literal(3)])
    .optional()
    .describe("Zoom level: 1 milestone, 2 normal, 3 atomic."),
  at: datetime.optional(),
  project: projectRef.optional(),
  task: taskRef.optional(),
};
type TimelineInput = z.output<z.ZodObject<typeof timelineFields>>;
export async function addTimeline(
  ctx: RunContext,
  input: TimelineInput,
  source?: typeof s.source.$inferSelect,
) {
  checkText(ctx, "timelineTitle", input.title, !!source);
  checkText(ctx, "timelineBody", input.body, !!source);
  const task = input.task === undefined ? null : await getTask(ctx, input.task);
  const projectId = input.project
    ? (await getProject(ctx, input.project)).id
    : (task?.projectId ?? source?.projectId);
  if (!projectId) validation("A timeline entry needs a project.");
  if (task?.projectId && task.projectId !== projectId)
    conflict("The task belongs to another project.");
  const inserted = await ctx.audit.insert("timeline", {
    projectId,
    title: input.title,
    body: input.body,
    at: input.at ?? source?.occurredAt ?? stamp(ctx),
    level: input.level,
    kind: input.kind,
    actorId: ctx.actor.id,
    taskId: task?.id,
    sourceId: source?.id,
  });
  await touchProjectActivity(ctx, projectId);
  return inserted;
}
const timelineAdd = defineOp({
  name: "timeline.add",
  summary: "Add an entry to a project timeline.",
  kind: "write",
  positional: ["project", "title"],
  input: z.strictObject(timelineFields),
  handler: addTimeline,
});
const timelineList = defineOp({
  name: "timeline.list",
  summary: "List timeline entries by project or zoom level.",
  kind: "read",
  positional: ["project"],
  input: z.strictObject({
    project: projectRef.optional(),
    level: timelineFields.level,
    limit,
  }),
  async handler(ctx, { project, level, limit }) {
    const parent = project ? await getProject(ctx, project) : undefined;
    return ctx.db
      .select({
        id: s.timelineEntry.id,
        at: s.timelineEntry.at,
        kind: s.timelineEntry.kind,
        level: s.timelineEntry.level,
        title: s.timelineEntry.title,
        body: s.timelineEntry.body,
        project: s.project.slug,
        taskId: s.timelineEntry.taskId,
        task: s.task.num,
        sourceId: s.timelineEntry.sourceId,
        actorId: s.timelineEntry.actorId,
      })
      .from(s.timelineEntry)
      .leftJoin(s.project, eq(s.project.id, s.timelineEntry.projectId))
      .leftJoin(s.task, eq(s.task.id, s.timelineEntry.taskId))
      .where(
        and(
          parent ? eq(s.timelineEntry.projectId, parent.id) : undefined,
          level ? lte(s.timelineEntry.level, level) : undefined,
        ),
      )
      .orderBy(desc(s.timelineEntry.at))
      .limit(limit ?? 100);
  },
});
const timelineRemove = defineOp({
  name: "timeline.remove",
  summary: "Remove a timeline entry.",
  kind: "destructive",
  positional: ["id"],
  input: z.strictObject({ id: recordId.describe("Timeline entry ID.") }),
  async handler(ctx, { id }) {
    const [row] = await ctx.db
      .select()
      .from(s.timelineEntry)
      .where(eq(s.timelineEntry.id, id));
    await ctx.audit.remove("timeline", found(row, "Timeline entry"));
    return { id };
  },
});

const docFields = {
  title,
  standMd: z
    .string()
    .nullable()
    .optional()
    .describe(
      "Short dated current state for humans (pleasant German, <=1800 chars).",
    ),
  standSources: z
    .array(z.string().trim().min(1).max(120))
    .max(30)
    .optional()
    .describe("Verlauf entry IDs or source pointers backing the Stand."),
  agentNotes: z
    .string()
    .nullable()
    .optional()
    .describe(
      "Dense technical notes for agents (IDs, commands, edge cases, <=4000 chars).",
    ),
  bodyMd: z.string().optional().describe("Markdown document body."),
  kind: z
    .enum(s.docKind.enumValues)
    .optional()
    .describe("Page kind: note, entity, or playbook."),
  entityType: z
    .string()
    .trim()
    .max(40)
    .nullable()
    .optional()
    .describe("Optional entity category (product, customer, process, etc.)."),
  aliases: z
    .array(z.string().trim().min(1).max(80))
    .max(20)
    .optional()
    .describe("Alternative names or old slugs for matching."),
  verifyEveryDays: z
    .number()
    .int()
    .min(7)
    .max(730)
    .nullable()
    .optional()
    .describe("Optional custom review interval in days."),
  playbook: docPlaybookSchema
    .nullable()
    .optional()
    .describe("Playbook structure when kind is playbook."),
  project: projectRef.nullable().optional(),
  parent: slug.nullable().optional().describe("Parent document slug."),
  sort: z.number().int().optional().describe("Sort order."),
};
type Doc = typeof s.doc.$inferSelect;

async function docPlacement(
  ctx: RunContext,
  project?: string | null,
  parent?: string | null,
  child?: Doc,
) {
  const parentDoc = parent ? await getDoc(ctx, parent) : undefined;
  const projectId =
    project === undefined
      ? (parentDoc?.projectId ?? child?.projectId ?? null)
      : project
        ? (await getProject(ctx, project)).id
        : null;
  const parentId =
    parent === undefined ? (child?.parentId ?? null) : (parentDoc?.id ?? null);
  await validateDocPlacement(
    ctx.db,
    { id: child?.id, parentId, projectId },
    child?.projectId !== projectId,
  );
  return { parentId, projectId };
}

export async function validateDocPlacement(
  db: Db,
  {
    id,
    parentId,
    projectId,
  }: { id?: string; parentId: string | null; projectId: string | null },
  checkChildren: boolean,
) {
  const seen = new Set([id]);
  for (let ancestorId = parentId; ancestorId; ) {
    if (seen.has(ancestorId))
      validation("A document cannot be placed in a parent cycle.");
    seen.add(ancestorId);
    const [ancestor] = await db
      .select({ parentId: s.doc.parentId, projectId: s.doc.projectId })
      .from(s.doc)
      .where(eq(s.doc.id, ancestorId));
    if (ancestorId === parentId && ancestor.projectId !== projectId)
      validation("A document and its parent must belong to the same project.");
    ancestorId = ancestor.parentId;
  }
  if (id && checkChildren) {
    const [descendant] = await db
      .select({ id: s.doc.id })
      .from(s.doc)
      .where(
        and(
          eq(s.doc.parentId, id),
          sql`${s.doc.projectId} is distinct from ${projectId}`,
        ),
      )
      .limit(1);
    if (descendant)
      validation("Move child documents before changing the project.");
  }
}
async function docView(ctx: Pick<RunContext, "db" | "origin">, doc: Doc) {
  const project = doc.projectId
    ? await ctx.db.query.project.findFirst({
        columns: { slug: true },
        where: eq(s.project.id, doc.projectId),
      })
    : undefined;
  return {
    ...doc,
    project: project?.slug ?? null,
    url: workspaceUrl(ctx, `/wiki/${doc.slug}`),
  };
}
async function version(ctx: RunContext, doc: Doc) {
  await ctx.audit.insert("doc_version", {
    docId: doc.id,
    title: doc.title,
    standMd: doc.standMd,
    agentNotes: doc.agentNotes,
    bodyMd: doc.bodyMd,
    actorId: ctx.actor.id,
    at: stamp(ctx),
  });
  return docView(ctx, doc);
}
async function updateDoc(
  ctx: RunContext,
  doc: Doc,
  values: Partial<typeof s.doc.$inferInsert>,
  writtenText = values.bodyMd,
) {
  checkText(ctx, "doc", writtenText);
  checkText(ctx, "docTitle", values.title);
  const settings = await getMemorySettings(ctx);
  if (values.standMd !== undefined) {
    checkStandText(ctx, values.standMd, settings.standMaxChars);
    checkAgentMemorySafety(ctx, values.standMd, "stand");
  }
  if (values.agentNotes !== undefined) {
    checkAgentNotesText(values.agentNotes, settings.agentNotesMaxChars);
    checkAgentMemorySafety(ctx, values.agentNotes, "agentNotes");
  }
  if (writtenText !== undefined) {
    checkAgentMemorySafety(ctx, writtenText, "body");
  }
  const now = new Date(
    Math.max(ctx.now.getTime(), Date.parse(doc.updatedAt) + 1),
  ).toISOString();
  const standChanged =
    values.standMd !== undefined && values.standMd !== doc.standMd;
  const agentNotesChanged =
    values.agentNotes !== undefined && values.agentNotes !== doc.agentNotes;
  const changed = await ctx.audit.update("doc", doc, {
    ...values,
    ...(standChanged
      ? { standUpdatedAt: now, standUpdatedBy: ctx.actor.id }
      : {}),
    ...(agentNotesChanged
      ? { agentNotesUpdatedAt: now, agentNotesUpdatedBy: ctx.actor.id }
      : {}),
    ...(ctx.actor.kind === "human" && values.archivedAt === undefined
      ? { staleFlaggedAt: null, fadedAt: null }
      : {}),
    updatedBy: ctx.actor.id,
    updatedAt: now,
  });
  await syncDocLinks(ctx, changed.id);
  await touchProjectActivity(ctx, changed.projectId ?? doc.projectId);
  return version(ctx, changed);
}
const docList = defineOp({
  name: "doc.list",
  summary: "List wiki documents.",
  kind: "read",
  input: z.strictObject({
    project: projectRef.optional(),
    kind: z.enum(s.docKind.enumValues).optional(),
    drafts: z.boolean().optional().describe("Include agent draft pages."),
    faded: z.boolean().optional().describe("Include faded pages."),
    archived: z.boolean().optional().describe("Include archived documents."),
    limit,
    offset,
  }),
  async handler(
    ctx,
    { project, kind, drafts, faded, archived, limit, offset },
  ) {
    const vis = memoryVisibility(ctx.actor);
    const parent = project ? await getProject(ctx, project) : undefined;
    const settings = await getMemorySettings(ctx);
    const rows = await ctx.db
      .select({
        id: s.doc.id,
        slug: s.doc.slug,
        title: s.doc.title,
        kind: s.doc.kind,
        entityType: s.doc.entityType,
        draft: s.doc.draft,
        ownerId: s.doc.ownerId,
        parentId: s.doc.parentId,
        project: s.project.slug,
        sort: s.doc.sort,
        standUpdatedAt: s.doc.standUpdatedAt,
        verifiedAt: s.doc.verifiedAt,
        verifyEveryDays: s.doc.verifyEveryDays,
        staleFlaggedAt: s.doc.staleFlaggedAt,
        fadedAt: s.doc.fadedAt,
        createdAt: s.doc.createdAt,
        updatedAt: s.doc.updatedAt,
        archivedAt: s.doc.archivedAt,
      })
      .from(s.doc)
      .leftJoin(s.project, eq(s.project.id, s.doc.projectId))
      .where(
        and(
          vis.canSeeDoc(),
          parent ? eq(s.doc.projectId, parent.id) : undefined,
          kind ? eq(s.doc.kind, kind) : undefined,
          drafts || archived ? undefined : eq(s.doc.draft, false),
          faded || archived ? undefined : isNull(s.doc.fadedAt),
          archived ? undefined : isNull(s.doc.archivedAt),
        ),
      )
      .orderBy(s.doc.sort, s.doc.title, s.doc.slug)
      .limit(limit ?? 100)
      .offset(offset ?? 0);
    return rows.map((row) => ({
      ...row,
      stale: isDocStale(row, settings, ctx.now),
      faded: Boolean(row.fadedAt),
    }));
  },
});
const docGet = defineOp({
  name: "doc.get",
  summary:
    "Read a wiki document with Stand, agentNotes, Verlauf, links, backlinks and open suggestions.",
  kind: "read",
  positional: ["slug"],
  input: z.strictObject({
    slug,
    allVerlauf: z
      .boolean()
      .optional()
      .describe("Return all Verlauf entries instead of folding older entries."),
  }),
  async handler(ctx, { slug, allVerlauf }) {
    const vis = memoryVisibility(ctx.actor);
    const doc = found(await resolveDocBySlugOrAlias(ctx, slug), "Document");
    const baseView = await docView(ctx, doc);
    const settings = await getMemorySettings(ctx);
    const [
      ownerRow,
      verlaufRows,
      verlaufTotalAgg,
      outgoingRows,
      backlinkDocs,
      linkedTasks,
      openSuggestions,
    ] = await Promise.all([
      doc.ownerId
        ? ctx.db
            .select({ handle: s.actor.handle, name: s.actor.name })
            .from(s.actor)
            .where(eq(s.actor.id, doc.ownerId))
            .limit(1)
        : Promise.resolve([]),
      ctx.db
        .select({
          id: s.docEntry.id,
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
          importId: s.docEntry.importId,
          actor: s.actor.handle,
          actorKind: s.actor.kind,
          createdAt: s.docEntry.createdAt,
        })
        .from(s.docEntry)
        .innerJoin(s.actor, eq(s.actor.id, s.docEntry.actorId))
        .where(
          and(
            eq(s.docEntry.docId, doc.id),
            ne(s.docEntry.reviewState, "rejected"),
          ),
        )
        .orderBy(desc(s.docEntry.at), desc(s.docEntry.createdAt))
        .limit(allVerlauf ? 500 : 10),
      ctx.db
        .select({ total: count() })
        .from(s.docEntry)
        .where(
          and(
            eq(s.docEntry.docId, doc.id),
            ne(s.docEntry.reviewState, "rejected"),
          ),
        ),
      ctx.db
        .select({
          id: s.docLink.id,
          targetKind: s.docLink.targetKind,
          rawTarget: s.docLink.rawTarget,
          label: s.docLink.label,
          docSlug: s.doc.slug,
          docTitle: s.doc.title,
          docFadedAt: s.doc.fadedAt,
          projectSlug: s.project.slug,
          projectName: s.project.name,
          taskNum: s.task.num,
          taskTitle: s.task.title,
        })
        .from(s.docLink)
        .leftJoin(
          s.doc,
          and(eq(s.doc.id, s.docLink.targetDocId), vis.canSeeDoc()),
        )
        .leftJoin(
          s.project,
          and(eq(s.project.id, s.docLink.targetProjectId), vis.canSeeProject()),
        )
        .leftJoin(
          s.task,
          and(eq(s.task.id, s.docLink.targetTaskId), vis.canSeeTask()),
        )
        .where(eq(s.docLink.fromDocId, doc.id)),
      ctx.db
        .select({
          slug: s.doc.slug,
          title: s.doc.title,
          kind: s.doc.kind,
          label: s.docLink.label,
        })
        .from(s.docLink)
        .innerJoin(s.doc, eq(s.doc.id, s.docLink.fromDocId))
        .where(
          and(
            vis.canSeeDoc(),
            eq(s.docLink.targetDocId, doc.id),
            isNull(s.doc.archivedAt),
            eq(s.doc.draft, false),
          ),
        ),
      doc.kind === "playbook"
        ? ctx.db
            .select({
              num: s.task.num,
              title: s.task.title,
              status: s.task.status,
              project: s.project.slug,
            })
            .from(s.task)
            .leftJoin(s.project, eq(s.project.id, s.task.projectId))
            .where(and(eq(s.task.playbookDocId, doc.id), vis.canSeeTask()))
            .orderBy(desc(s.task.createdAt))
            .limit(30)
        : Promise.resolve([]),
      ctx.db
        .select({
          id: s.docSuggestion.id,
          title: s.docSuggestion.title,
          standMd: s.docSuggestion.standMd,
          agentNotes: s.docSuggestion.agentNotes,
          bodyMd: s.docSuggestion.bodyMd,
          kind: s.docSuggestion.kind,
          playbook: s.docSuggestion.playbook,
          reason: s.docSuggestion.reason,
          author: s.actor.handle,
          authorKind: s.actor.kind,
          createdAt: s.docSuggestion.createdAt,
        })
        .from(s.docSuggestion)
        .innerJoin(s.actor, eq(s.actor.id, s.docSuggestion.authorId))
        .where(
          and(
            eq(s.docSuggestion.docId, doc.id),
            isNull(s.docSuggestion.resolvedAt),
          ),
        )
        .orderBy(desc(s.docSuggestion.createdAt)),
    ]);

    const totalVerlaufCount = verlaufTotalAgg[0]?.total ?? verlaufRows.length;
    const olderVerlaufCount = Math.max(
      0,
      totalVerlaufCount - verlaufRows.length,
    );

    return {
      ...baseView,
      owner: ownerRow[0]?.handle ?? null,
      stale: isDocStale(doc, settings, ctx.now),
      faded: Boolean(doc.fadedAt),
      verlauf: verlaufRows,
      totalVerlaufCount,
      olderVerlaufCount,
      links: outgoingRows.map((l) => ({
        targetKind: l.targetKind,
        rawTarget: l.rawTarget,
        label: l.label,
        resolved: Boolean(l.docSlug || l.projectSlug || l.taskNum),
        faded: Boolean(l.docFadedAt),
        slug: l.docSlug ?? l.projectSlug ?? null,
        title: l.docTitle ?? l.projectName ?? l.taskTitle ?? null,
        taskNum: l.taskNum ?? null,
      })),
      backlinks: backlinkDocs,
      playbookTasks: linkedTasks,
      suggestions: openSuggestions,
    };
  },
});
const docCreate = defineOp({
  name: "doc.create",
  summary:
    "Create a wiki document (agent pages start as drafts; checks duplicates).",
  kind: "write",
  positional: ["slug", "title"],
  input: z.strictObject({
    slug,
    ...docFields,
    confirmed: z
      .boolean()
      .optional()
      .describe("Skip draft mode when your human dictated this exact page."),
    force: z
      .boolean()
      .optional()
      .describe("Human-only override to bypass duplicate page warning."),
  }),
  async handler(ctx, { project, parent, confirmed, force, ...input }) {
    const settings = await getMemorySettings(ctx);
    checkText(ctx, "doc", input.bodyMd);
    checkText(ctx, "docTitle", input.title);
    checkStandText(ctx, input.standMd, settings.standMaxChars);
    checkAgentNotesText(input.agentNotes, settings.agentNotesMaxChars);
    checkAgentMemorySafety(ctx, input.standMd, "stand");
    checkAgentMemorySafety(ctx, input.agentNotes, "agentNotes");
    checkAgentMemorySafety(ctx, input.bodyMd, "body");
    if (input.kind === "playbook" && !input.playbook) {
      validation(
        "Playbook pages require a playbook object (purpose, whenToUse, requires, steps).",
      );
    }

    if (ctx.actor.kind === "agent" || !force) {
      const dup = await findDuplicateDoc(ctx, {
        title: input.title,
        standMd: input.standMd,
        bodyMd: input.bodyMd,
      });
      if (dup) {
        const hint = `Add a Verlauf entry to "${dup.slug}" with doc.remember instead of creating a duplicate page.`;
        conflict(
          `Similar page already exists: "${dup.title}" (slug: ${dup.slug}). ${hint}`,
          hint,
        );
      }
    }

    await checkAgentDailyLimit(ctx, "page", settings);
    const placement = await docPlacement(ctx, project, parent);
    const isAgent = ctx.actor.kind === "agent";
    const draft = isAgent && !confirmed;
    const ownerId =
      isAgent && ctx.actor.ownerId ? ctx.actor.ownerId : ctx.actor.id;
    const now = stamp(ctx);
    const normalizedAliases = (input.aliases ?? []).map((a) =>
      a.trim().toLowerCase(),
    );
    const created = await ctx.audit.insert("doc", {
      ...input,
      aliases: normalizedAliases,
      ...placement,
      ownerId,
      draft,
      standUpdatedAt: input.standMd ? now : null,
      standUpdatedBy: input.standMd ? ctx.actor.id : null,
      agentNotesUpdatedAt: input.agentNotes ? now : null,
      agentNotesUpdatedBy: input.agentNotes ? ctx.actor.id : null,
      verifiedAt: draft ? null : now,
      verifiedBy: draft ? null : ctx.actor.id,
      createdBy: ctx.actor.id,
      updatedBy: ctx.actor.id,
      updatedAt: now,
    });
    await syncDocLinks(ctx, created.id);
    await touchProjectActivity(ctx, created.projectId);
    return version(ctx, created);
  },
});
const docUpdate = defineOp({
  name: "doc.update",
  summary:
    "Update a wiki document and keep a version (agent changes to Stand, agentNotes, or playbook become suggestions).",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({
    slug,
    title: title.optional(),
    standMd: docFields.standMd,
    standSources: docFields.standSources,
    agentNotes: docFields.agentNotes,
    bodyMd: docFields.bodyMd,
    kind: docFields.kind,
    entityType: docFields.entityType,
    aliases: docFields.aliases,
    verifyEveryDays: docFields.verifyEveryDays,
    playbook: docFields.playbook,
    owner: actorRef.nullable().optional().describe("New page owner handle."),
    reason: z
      .string()
      .trim()
      .max(300)
      .optional()
      .describe(
        "Short reason or source for the change (shown on suggestions).",
      ),
    newSlug: slug.optional().describe("New URL slug."),
    expectedUpdatedAt: z
      .string()
      .min(1)
      .max(64)
      .optional()
      .describe("Current updatedAt from doc.get."),
  }),
  async handler(
    ctx,
    { slug, newSlug, expectedUpdatedAt, owner: ownerHandle, reason, ...values },
  ) {
    const doc = found(await resolveDocBySlugOrAlias(ctx, slug), "Document");
    if (expectedUpdatedAt !== undefined && expectedUpdatedAt !== doc.updatedAt)
      conflict("The document changed since it was read.");

    const patch = {
      ...(values.title !== undefined && values.title !== doc.title
        ? { title: values.title }
        : {}),
      ...(values.standMd !== undefined && values.standMd !== doc.standMd
        ? { standMd: values.standMd }
        : {}),
      ...(values.agentNotes !== undefined &&
      values.agentNotes !== doc.agentNotes
        ? { agentNotes: values.agentNotes }
        : {}),
      ...(values.bodyMd !== undefined && values.bodyMd !== doc.bodyMd
        ? { bodyMd: values.bodyMd }
        : {}),
      ...(values.kind !== undefined && values.kind !== doc.kind
        ? { kind: values.kind }
        : {}),
      ...(values.playbook !== undefined ? { playbook: values.playbook } : {}),
    };

    if (
      Object.keys(patch).length > 0 &&
      (await requiresDocSuggestion(ctx, doc, patch))
    ) {
      return createDocSuggestion(ctx, doc, patch, reason);
    }

    const ownerId =
      ownerHandle === undefined
        ? undefined
        : ownerHandle
          ? (await getActor(ctx, ownerHandle)).id
          : null;
    const nextAliases =
      newSlug && newSlug !== doc.slug
        ? [
            ...new Set([
              ...(values.aliases ?? doc.aliases ?? []).map((a) =>
                a.trim().toLowerCase(),
              ),
              doc.slug.toLowerCase(),
            ]),
          ]
        : values.aliases?.map((a) => a.trim().toLowerCase());

    const updated = await updateDoc(ctx, doc, {
      ...values,
      ...(ownerId !== undefined ? { ownerId } : {}),
      ...(nextAliases !== undefined ? { aliases: nextAliases } : {}),
      slug: newSlug,
    });
    if (newSlug && newSlug !== doc.slug) {
      await rewriteLinksOnDocRename(ctx, doc.id, doc.slug, newSlug);
    }
    return updated;
  },
});
const docEdit = defineOp({
  name: "doc.edit",
  summary:
    "Replace one exact match in a wiki document (suggestions on human-owned structured pages).",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({
    slug,
    old: z.string().min(1).describe("Exact text to replace."),
    new: z.string().describe("Replacement text."),
    reason: z.string().trim().max(300).optional(),
  }),
  async handler(ctx, { slug, old, new: replacement, reason }) {
    const doc = found(await resolveDocBySlugOrAlias(ctx, slug), "Document");
    const start = doc.bodyMd.indexOf(old);
    if (start < 0)
      conflict(
        "old: No exact match. Read the current document and copy the text verbatim.",
      );
    if (doc.bodyMd.indexOf(old, start + 1) >= 0)
      conflict(
        "old: Multiple matches. Include surrounding text to make the match unique.",
      );
    const nextBody =
      doc.bodyMd.slice(0, start) +
      replacement +
      doc.bodyMd.slice(start + old.length);
    if (await requiresDocSuggestion(ctx, doc, { bodyMd: nextBody })) {
      return createDocSuggestion(ctx, doc, { bodyMd: nextBody }, reason);
    }
    return updateDoc(ctx, doc, { bodyMd: nextBody }, replacement);
  },
});
const docMove = defineOp({
  name: "doc.move",
  summary: "Move or reorder a wiki document.",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({
    slug,
    parent: docFields.parent,
    project: docFields.project,
    sort: docFields.sort,
  }),
  async handler(ctx, { slug, project, parent, sort }) {
    const doc = await getDoc(ctx, slug);
    return updateDoc(ctx, doc, {
      ...(await docPlacement(ctx, project, parent, doc)),
      sort,
    });
  },
});
const docArchive = defineOp({
  name: "doc.archive",
  summary: "Archive a wiki document.",
  kind: "destructive",
  positional: ["slug"],
  input: z.strictObject({ slug }),
  async handler(ctx, { slug }) {
    const doc = await getDoc(ctx, slug);
    return doc.archivedAt
      ? docView(ctx, doc)
      : updateDoc(ctx, doc, { archivedAt: stamp(ctx) });
  },
});
const docHistory = defineOp({
  name: "doc.history",
  summary: "List versions of a wiki document.",
  kind: "read",
  positional: ["slug"],
  input: z.strictObject({ slug, limit }),
  async handler(ctx, { slug, limit }) {
    const doc = await getDoc(ctx, slug);
    return ctx.db
      .select({
        id: s.docVersion.id,
        title: s.docVersion.title,
        at: s.docVersion.at,
        actor: s.actor.handle,
      })
      .from(s.docVersion)
      .innerJoin(s.actor, eq(s.actor.id, s.docVersion.actorId))
      .where(eq(s.docVersion.docId, doc.id))
      .orderBy(desc(s.docVersion.at), desc(s.docVersion.createdAt))
      .limit(limit ?? 100);
  },
});
const docRestore = defineOp({
  name: "doc.restore",
  summary: "Restore a wiki version or unarchive/wake a document.",
  kind: "write",
  positional: ["slug", "version"],
  input: z.strictObject({
    slug,
    version: recordId.optional().describe("Restore this version's text."),
  }),
  async handler(ctx, { slug, version }) {
    const doc = await getDoc(ctx, slug);
    if (!version)
      return doc.archivedAt || doc.fadedAt || doc.staleFlaggedAt
        ? updateDoc(ctx, doc, {
            archivedAt: null,
            fadedAt: null,
            staleFlaggedAt: null,
          })
        : docView(ctx, doc);
    const [row] = await ctx.db
      .select()
      .from(s.docVersion)
      .where(and(eq(s.docVersion.docId, doc.id), eq(s.docVersion.id, version)));
    const saved = found(row, "Document version");
    return updateDoc(ctx, doc, {
      title: saved.title,
      standMd: saved.standMd,
      agentNotes: saved.agentNotes,
      bodyMd: saved.bodyMd,
    });
  },
});

export const projectOps = [
  list,
  get,
  create,
  update,
  status,
  archive,
  timelineAdd,
  timelineList,
  timelineRemove,
  docList,
  docGet,
  docCreate,
  docUpdate,
  docEdit,
  docMove,
  docArchive,
  docHistory,
  docRestore,
] as const;
