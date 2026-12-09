import {
  and,
  count,
  desc,
  eq,
  getTableColumns,
  gte,
  inArray,
  isNotNull,
  isNull,
  like,
  lt,
  lte,
  sql,
} from "drizzle-orm";
import { z } from "zod";
import { guardAgentPage } from "../agent-page.ts";
import { isAreaOn, readAreas, requireEnabled } from "../areas.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { conflict, found, validation } from "../errors.ts";
import {
  freeSlug,
  pickProjectColor,
  projectNameKey,
  slugify,
} from "../project-identity.ts";
import { nearDuplicate, workThresholds } from "../similar.ts";
import { isTimeOwner, timeOwner } from "../time/access.ts";
import { dayAt, range, timezone } from "../time/calendar.ts";
import { cents, clientRef, getClient } from "../time/master.ts";
import { defineOp, idempotencyKey, type RunContext } from "./define.ts";
import { Deletion, dryRun } from "./deletion.ts";
import {
  body,
  checkText,
  datetime,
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

type Project = typeof s.project.$inferSelect;
function publicProject<T extends Project>(project: T, money: boolean) {
  const { hourlyRateCents, budgetCents, ...values } = project;
  return { ...values, ...(money ? { hourlyRateCents, budgetCents } : {}) };
}
function withoutProjectTime<T extends Project>(project: T) {
  return {
    ...project,
    clientId: null,
    billable: false,
    hourlyRateCents: null,
    budgetMinutes: null,
    budgetCents: null,
    budgetMonthly: false,
  };
}

async function projectView(ctx: RunContext, project: Project) {
  const time = await isAreaOn(ctx.db, "time");
  const client =
    time && project.clientId ? await getClient(ctx, project.clientId) : null;
  return {
    ...publicProject(
      time ? project : withoutProjectTime(project),
      time && (await isTimeOwner(ctx)),
    ),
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
  budgetCents: cents
    .nullable()
    .optional()
    .describe("Money budget in cents, owner only."),
  budgetMonthly: z.boolean().optional().describe("Reset budgets monthly."),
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
    archivedOnly: z
      .boolean()
      .optional()
      .describe("Only archived projects, newest archived first."),
    tier: fields.tier.optional(),
    limit,
  }),
  async handler(ctx, { archived, archivedOnly, tier, limit }) {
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
          archivedOnly
            ? isNotNull(s.project.archivedAt)
            : archived
              ? undefined
              : isNull(s.project.archivedAt),
          tier ? eq(s.project.tier, tier) : undefined,
        ),
      )
      .groupBy(s.project.id, s.client.id)
      .orderBy(
        ...(archivedOnly ? [desc(s.project.archivedAt)] : []),
        s.project.sort,
        s.project.name,
      )
      .limit(limit ?? 100);
    const time = await isAreaOn(ctx.db, "time");
    const money = time && (await isTimeOwner(ctx));
    return rows.map((row) =>
      publicProject(
        time ? row : { ...withoutProjectTime(row), client: null },
        money,
      ),
    );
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
  return project;
}

/** A subproject lives in its parent's area. */
function sameAreaAsParent(
  tier: string,
  parent: { tier: string; name: string },
) {
  if (tier !== parent.tier)
    validation(
      `A subproject stays in its parent's area: "${parent.name}" is in ${parent.tier}.`,
      `Use tier ${parent.tier}, or move the parent project instead.`,
    );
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
/** Why `slug` cannot be used, phrased so an agent knows the next call. */
function slugTaken(holder: typeof s.project.$inferSelect): never {
  return holder.archivedAt
    ? conflict(
        `Project slug "${holder.slug}" belongs to the archived project "${holder.name}".`,
        `Restore it with project.restore ${holder.slug}, or choose another slug.`,
      )
    : conflict(
        `Project slug "${holder.slug}" is already used by "${holder.name}".`,
        `Use project.get ${holder.slug}, or choose another slug.`,
      );
}

/**
 * A project that already carries `name` (case and spacing aside) in the same
 * place: top level, or under the same parent. An active one wins over an
 * archived one. Independent of slugs, so "Müller!" is found after it got
 * `mueller-2`, after a rename, or when it was created with its own slug.
 */
async function sameNamedProject(
  ctx: RunContext,
  name: string,
  parentId: string | null,
) {
  const key = projectNameKey(name);
  const rows = await ctx.db
    .select()
    .from(s.project)
    .where(
      and(
        sql`btrim(lower(regexp_replace(${s.project.name}, '\\s+', ' ', 'g'))) = ${key}`,
        parentId
          ? eq(s.project.parentId, parentId)
          : isNull(s.project.parentId),
      ),
    );
  return rows.find((row) => !row.archivedAt) ?? rows[0];
}

/**
 * The slug for a new project. The same name in the same place (archived or
 * not) is a conflict that points at the existing project. Given explicitly,
 * the slug must be free; derived from the name, a taken slug becomes the
 * next free one ("mueller-2").
 */
async function newProjectSlug(
  ctx: RunContext,
  name: string,
  parentId: string | null,
  given?: string,
) {
  const twin = await sameNamedProject(ctx, name, parentId);
  if (twin) slugTaken(twin);
  const base = given ?? slugify(name);
  const rows = await ctx.db
    .select()
    .from(s.project)
    .where(like(s.project.slug, `${base}%`));
  const holder = rows.find((row) => row.slug === base);
  if (!holder) return base;
  if (given) slugTaken(holder);
  return freeSlug(base, new Set(rows.map((row) => row.slug)));
}

const create = defineOp({
  name: "project.create",
  summary: "Create a project.",
  kind: "write",
  positional: ["slug", "name"],
  input: z.strictObject({
    slug: slug
      .optional()
      .describe(
        "Lowercase slug with hyphens. Derived from the name when omitted.",
      ),
    ...fields,
    color: fields.color.describe(
      "Display color. A top-level project gets a bead no other active one wears when omitted.",
    ),
  }),
  async handler(ctx, { parent, client, slug: given, color, ...values }) {
    if (
      [
        client,
        values.billable,
        values.budgetMinutes,
        values.hourlyRateCents,
        values.budgetCents,
        values.budgetMonthly,
      ].some((value) => value !== undefined)
    )
      requireEnabled(await readAreas(ctx.db), "time");
    if (
      values.hourlyRateCents !== undefined ||
      values.budgetCents !== undefined
    )
      await timeOwner(ctx);
    if (values.focus && values.tier !== "produkt")
      validation("Only a product can have a focus.");
    const parentProject = parent ? await validParent(ctx, parent) : null;
    if (parentProject) sameAreaAsParent(values.tier, parentProject);
    const parentId = parentProject?.id ?? null;
    const clientId = client ? (await getClient(ctx, client)).id : null;
    const slug = await newProjectSlug(ctx, values.name, parentId, given);
    const used =
      color === undefined && !parentId
        ? await ctx.db
            .select({ color: s.project.color })
            .from(s.project)
            .where(
              and(isNull(s.project.archivedAt), isNull(s.project.parentId)),
            )
        : null;
    return projectView(
      ctx,
      await ctx.audit.insert("project", {
        ...values,
        slug,
        color: used ? pickProjectColor(used.map((row) => row.color)) : color,
        parentId,
        clientId,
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
    if (
      [
        client,
        values.billable,
        values.budgetMinutes,
        values.hourlyRateCents,
        values.budgetCents,
        values.budgetMonthly,
      ].some((value) => value !== undefined)
    )
      requireEnabled(await readAreas(ctx.db), "time");
    if (
      values.hourlyRateCents !== undefined ||
      values.budgetCents !== undefined
    )
      await timeOwner(ctx);
    const project = await getProject(ctx, slug);
    if (newSlug && newSlug !== project.slug) {
      const [holder] = await ctx.db
        .select()
        .from(s.project)
        .where(eq(s.project.slug, newSlug));
      if (holder) slugTaken(holder);
    }
    // Where the project hangs after this write decides which area it may
    // be in: under a parent, the parent's area (reparenting adopts it, and
    // a child stuck in another area can be moved back); detached, any.
    const destination =
      parent === undefined
        ? project.parentId
          ? await ctx.db.query.project.findFirst({
              where: eq(s.project.id, project.parentId),
            })
          : null
        : parent
          ? await validParent(ctx, parent, project)
          : null;
    const tier =
      values.tier ?? (parent && destination ? destination.tier : project.tier);
    // Only a write that moves the project is held to the rule, so a child
    // that sits in another area from before the rule can still be renamed.
    if (destination && (parent !== undefined || tier !== project.tier))
      sameAreaAsParent(tier, destination);
    const focus = values.focus === undefined ? project.focus : values.focus;
    if (focus && tier !== "produkt")
      validation(
        "Only a product can have a focus.",
        "Clear the focus when changing the tier.",
      );
    if (tier !== project.tier) {
      // A subproject lives in its parent's area: the whole family moves, and
      // every task's side follows the new area, in this one write.
      const children = await ctx.db
        .select()
        .from(s.project)
        .where(eq(s.project.parentId, project.id));
      for (const child of children)
        await ctx.audit.update("project", child, {
          tier,
          ...(tier !== "produkt" && child.focus ? { focus: null } : {}),
        });
      const family = [project.id, ...children.map((child) => child.id)];
      const tasks = await ctx.db
        .select()
        .from(s.task)
        .where(inArray(s.task.projectId, family));
      for (const task of tasks)
        await ctx.audit.update("task", task, {
          side: tier === "produkt" ? (task.side ?? "produkt") : null,
          updatedAt: stamp(ctx),
        });
    }
    const parentId =
      parent === undefined ? undefined : (destination?.id ?? null);
    const clientId =
      client === undefined
        ? undefined
        : client
          ? (await getClient(ctx, client)).id
          : null;
    const updated = await ctx.audit.update("project", project, {
      ...values,
      tier,
      clientId,
      slug: newSlug,
      parentId,
      focus,
    });
    if (newSlug && newSlug !== project.slug)
      await renamePortfolioProject(ctx, project.slug, newSlug);
    return projectView(ctx, updated);
  },
});
export async function setProjectStatus(
  ctx: RunContext,
  slug: string,
  text: string,
) {
  checkText(ctx, "status", text);
  return ctx.audit.update("project", await getProject(ctx, slug), {
    statusText: text,
    statusAt: stamp(ctx),
    statusBy: ctx.actor.id,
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
const restore = defineOp({
  name: "project.restore",
  summary: "Restore an archived project.",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({ slug: projectRef }),
  async handler(ctx, { slug }) {
    const project = await getProject(ctx, slug);
    return projectView(
      ctx,
      project.archivedAt
        ? await ctx.audit.update("project", project, { archivedAt: null })
        : project,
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
  return ctx.audit.insert("timeline", {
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
}
/**
 * Entries on the same project timeline and the same day (workspace time)
 * that read like the new one: trigram similarity on title and body, as for
 * tasks (similar.ts). The closest first, at most three; entries the caller
 * named as checked are left out.
 */
async function similarEntries(
  ctx: RunContext,
  input: TimelineInput,
  checked: ReadonlySet<string>,
) {
  const projectId = input.project
    ? (await getProject(ctx, input.project)).id
    : input.task !== undefined
      ? (await getTask(ctx, input.task)).projectId
      : null;
  if (!projectId) return [];
  const zone = timezone(ctx);
  const day = dayAt(input.at ?? ctx.now, zone);
  const { start, end } = range(zone, day, day);
  const rows = await ctx.db
    .select({
      id: s.timelineEntry.id,
      at: s.timelineEntry.at,
      kind: s.timelineEntry.kind,
      title: s.timelineEntry.title,
      body: s.timelineEntry.body,
      project: s.project.slug,
      actor: s.actor.handle,
    })
    .from(s.timelineEntry)
    .innerJoin(s.project, eq(s.project.id, s.timelineEntry.projectId))
    .innerJoin(s.actor, eq(s.actor.id, s.timelineEntry.actorId))
    .where(
      and(
        eq(s.timelineEntry.projectId, projectId),
        gte(s.timelineEntry.at, new Date(start ?? 0).toISOString()),
        lt(s.timelineEntry.at, new Date(end ?? 0).toISOString()),
      ),
    );
  const found: (Omit<(typeof rows)[number], "body"> & { day: string })[] = [];
  let left = rows.filter((row) => !checked.has(row.id));
  while (found.length < 3) {
    const best = nearDuplicate(input, left, workThresholds);
    if (!best) break;
    const { body: _, ...entry } = best.item;
    found.push({ ...entry, day });
    left = left.filter((row) => row !== best.item);
  }
  return found;
}

const timelineAdd = defineOp({
  name: "timeline.add",
  mcp: "code-only",
  summary: "Add an entry to a project timeline.",
  kind: "write",
  positional: ["project", "title"],
  input: z.strictObject({
    idempotencyKey: idempotencyKey.optional(),
    ...timelineFields,
    notDuplicateOf: z
      .array(recordId)
      .max(20)
      .optional()
      .describe(
        "Entries you checked that look similar but are different events.",
      ),
  }),
  async handler(ctx, { notDuplicateOf, ...input }) {
    // Look before recording: an agent's second entry for the same event on
    // the same day is refused and named; a person sees what looks similar.
    const similar = await similarEntries(ctx, input, new Set(notDuplicateOf));
    if (ctx.actor.kind === "agent" && similar[0]) {
      const [match] = similar;
      conflict(
        `"${match.title}" (${match.kind}, @${match.actor}) is already on the ${match.project} timeline for ${match.day}. Nothing added.`,
        `Put what is new into the task or page it concerns. If yours is a different event, add it again with notDuplicateOf: ["${match.id}"].`,
      );
    }
    const entry = await addTimeline(ctx, input);
    return similar.length ? { ...entry, similar } : entry;
  },
});
const timelineList = defineOp({
  name: "timeline.list",
  mcp: "code-only",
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
  mcp: "code-only",
  summary: "Remove a timeline entry.",
  kind: "destructive",
  positional: ["id"],
  input: z.strictObject({
    id: recordId.describe("Timeline entry ID."),
    dryRun,
  }),
  async handler(ctx, { id, dryRun }) {
    const [row] = await ctx.db
      .select()
      .from(s.timelineEntry)
      .where(eq(s.timelineEntry.id, id));
    const plan = new Deletion(ctx, id, dryRun);
    plan.remove(
      "timeline",
      [found(row, "Timeline entry")],
      ({ title }) => title,
    );
    return plan.finish("Removed timeline entry.");
  },
});

const docFields = {
  title,
  bodyMd: z.string().optional().describe("Markdown document body."),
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
  // A parent decides the project, also when it is in no project (Allgemein).
  const projectId =
    project === undefined
      ? parentDoc
        ? parentDoc.projectId
        : (child?.projectId ?? null)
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
async function docView(
  ctx: Pick<RunContext, "db" | "origin" | "actor">,
  doc: Doc,
) {
  const [project, editor, pin] = await Promise.all([
    doc.projectId
      ? ctx.db.query.project.findFirst({
          columns: { slug: true },
          where: eq(s.project.id, doc.projectId),
        })
      : undefined,
    ctx.db.query.actor.findFirst({
      columns: { handle: true },
      where: eq(s.actor.id, doc.updatedBy),
    }),
    ctx.db.query.docPin.findFirst({
      columns: { createdAt: true },
      where: and(
        eq(s.docPin.docId, doc.id),
        eq(s.docPin.actorId, ctx.actor.id),
      ),
    }),
  ]);
  return {
    ...doc,
    project: project?.slug ?? null,
    /** Handle of whoever changed the page last. */
    editor: editor?.handle ?? null,
    /** When the caller pinned the page, or null. */
    pinnedAt: pin?.createdAt ?? null,
    url: workspaceUrl(ctx, `/wiki/${doc.slug}`),
  };
}
async function version(ctx: RunContext, doc: Doc) {
  await ctx.audit.insert("doc_version", {
    docId: doc.id,
    title: doc.title,
    bodyMd: doc.bodyMd,
    actorId: ctx.actor.id,
    // The page's own time, which only moves forward: versions sort like it.
    at: doc.updatedAt,
  });
  return docView(ctx, doc);
}
async function updateDoc(
  ctx: RunContext,
  doc: Doc,
  values: Partial<typeof s.doc.$inferInsert>,
  writtenText = values.bodyMd,
) {
  guardAgentPage(ctx.actor, doc, values);
  checkText(ctx, "doc", writtenText);
  checkText(ctx, "docTitle", values.title);
  const changed = await ctx.audit.update("doc", doc, {
    ...values,
    updatedBy: ctx.actor.id,
    updatedAt: new Date(
      Math.max(ctx.now.getTime(), Date.parse(doc.updatedAt) + 1),
    ).toISOString(),
  });
  return version(ctx, changed);
}
const docList = defineOp({
  name: "doc.list",
  summary: "List wiki documents.",
  kind: "read",
  input: z.strictObject({
    project: projectRef.optional(),
    archived: z.boolean().optional().describe("Include archived documents."),
    pinned: z.boolean().optional().describe("Only your pins, in pin order."),
    limit,
    offset,
  }),
  async handler(ctx, { project, archived, pinned, limit, offset }) {
    const parent = project ? await getProject(ctx, project) : undefined;
    return ctx.db
      .select({
        id: s.doc.id,
        slug: s.doc.slug,
        title: s.doc.title,
        parentId: s.doc.parentId,
        project: s.project.slug,
        sort: s.doc.sort,
        updatedAt: s.doc.updatedAt,
        editor: s.actor.handle,
        pinnedAt: s.docPin.createdAt,
        archivedAt: s.doc.archivedAt,
      })
      .from(s.doc)
      .leftJoin(s.project, eq(s.project.id, s.doc.projectId))
      .leftJoin(s.actor, eq(s.actor.id, s.doc.updatedBy))
      .leftJoin(
        s.docPin,
        and(eq(s.docPin.docId, s.doc.id), eq(s.docPin.actorId, ctx.actor.id)),
      )
      .where(
        and(
          parent ? eq(s.doc.projectId, parent.id) : undefined,
          archived ? undefined : isNull(s.doc.archivedAt),
          pinned ? isNotNull(s.docPin.id) : undefined,
        ),
      )
      .orderBy(
        ...(pinned ? [s.docPin.createdAt] : []),
        s.doc.sort,
        s.doc.title,
        s.doc.slug,
      )
      .limit(limit ?? 100)
      .offset(offset ?? 0);
  },
});
const docGet = defineOp({
  name: "doc.get",
  summary: "Read a wiki document.",
  kind: "read",
  positional: ["slug"],
  input: z.strictObject({ slug }),
  async handler(ctx, { slug }) {
    const doc = await getDoc(ctx, slug);
    return docView(ctx, doc);
  },
});
const docCreate = defineOp({
  name: "doc.create",
  summary: "Create a wiki document.",
  kind: "write",
  positional: ["slug", "title"],
  input: z.strictObject({
    slug,
    ...docFields,
    idempotencyKey: idempotencyKey.optional(),
  }),
  async handler(ctx, { project, parent, ...input }) {
    guardAgentPage(ctx.actor, input);
    checkText(ctx, "doc", input.bodyMd);
    checkText(ctx, "docTitle", input.title);
    const placement = await docPlacement(ctx, project, parent);
    return version(
      ctx,
      await ctx.audit.insert("doc", {
        ...input,
        ...placement,
        createdBy: ctx.actor.id,
        updatedBy: ctx.actor.id,
        updatedAt: stamp(ctx),
      }),
    );
  },
});
const docUpdate = defineOp({
  name: "doc.update",
  summary: "Update a wiki document and keep a version.",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({
    slug,
    title: title.optional(),
    bodyMd: docFields.bodyMd,
    newSlug: slug.optional().describe("New URL slug."),
    expectedUpdatedAt: z
      .string()
      .min(1)
      .max(64)
      .optional()
      .describe("Current updatedAt from doc.get."),
  }),
  async handler(ctx, { slug, newSlug, expectedUpdatedAt, ...values }) {
    const doc = await getDoc(ctx, slug);
    if (expectedUpdatedAt !== undefined && expectedUpdatedAt !== doc.updatedAt)
      conflict("The document changed since it was read.");
    return updateDoc(ctx, doc, {
      ...values,
      slug: newSlug,
    });
  },
});
const docEdit = defineOp({
  name: "doc.edit",
  summary: "Replace one exact match in a wiki document.",
  kind: "write",
  positional: ["slug"],
  input: z.strictObject({
    slug,
    old: z.string().min(1).describe("Exact text to replace."),
    new: z.string().describe("Replacement text."),
  }),
  async handler(ctx, { slug, old, new: replacement }) {
    const doc = await getDoc(ctx, slug);
    const start = doc.bodyMd.indexOf(old);
    if (start < 0)
      conflict(
        "old: No exact match. Read the current document and copy the text verbatim.",
      );
    if (doc.bodyMd.indexOf(old, start + 1) >= 0)
      conflict(
        "old: Multiple matches. Include surrounding text to make the match unique.",
      );
    return updateDoc(
      ctx,
      doc,
      {
        bodyMd:
          doc.bodyMd.slice(0, start) +
          replacement +
          doc.bodyMd.slice(start + old.length),
      },
      replacement,
    );
  },
});
/** Pages under one parent (or at the top of one project), in tree order. */
function siblingDocs(
  ctx: RunContext,
  parentId: string | null,
  projectId: string | null,
) {
  return ctx.db
    .select()
    .from(s.doc)
    .where(
      and(
        parentId
          ? eq(s.doc.parentId, parentId)
          : and(
              isNull(s.doc.parentId),
              sql`${s.doc.projectId} is not distinct from ${projectId}`,
            ),
        isNull(s.doc.archivedAt),
      ),
    )
    .orderBy(s.doc.sort, s.doc.title, s.doc.slug);
}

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
    before: slug.optional().describe("Place before this sibling."),
    after: slug.optional().describe("Place after this sibling."),
  }),
  async handler(ctx, { slug, project, parent, sort, before, after }) {
    const doc = await getDoc(ctx, slug);
    const anchorSlug = before ?? after;
    if (before && after) validation("Use before or after, not both.");
    if (anchorSlug && sort !== undefined)
      validation("Use sort or before/after, not both.");
    let placement: { parentId: string | null; projectId: string | null };
    let order: Doc[] | undefined;
    if (anchorSlug) {
      const anchor = await getDoc(ctx, anchorSlug);
      if (anchor.id === doc.id)
        validation("A page cannot be placed next to itself.");
      placement = { parentId: anchor.parentId, projectId: anchor.projectId };
      const asked = await docPlacement(ctx, project, parent, doc);
      if (
        (parent !== undefined && asked.parentId !== placement.parentId) ||
        (project !== undefined && asked.projectId !== placement.projectId)
      )
        validation(
          "before/after: The page you place next to has a different parent or project.",
        );
      await validateDocPlacement(
        ctx.db,
        { id: doc.id, ...placement },
        doc.projectId !== placement.projectId,
      );
      const siblings = (
        await siblingDocs(ctx, placement.parentId, placement.projectId)
      ).filter((row) => row.id !== doc.id);
      const index = siblings.findIndex((row) => row.id === anchor.id);
      siblings.splice(before ? index : index + 1, 0, doc);
      order = siblings;
    } else {
      placement = await docPlacement(ctx, project, parent, doc);
      const moved =
        placement.parentId !== doc.parentId ||
        placement.projectId !== doc.projectId;
      if (sort === undefined && moved) {
        // A page moved into a new parent goes to the end of its siblings.
        const siblings = await siblingDocs(
          ctx,
          placement.parentId,
          placement.projectId,
        );
        const last = siblings.filter((row) => row.id !== doc.id).at(-1);
        sort = last ? last.sort + 10 : 0;
      }
    }
    // Moving changes no text: no version, and an open editor keeps its base.
    const changed = await ctx.audit.update("doc", doc, {
      ...placement,
      sort: order ? order.indexOf(doc) * 10 + 10 : (sort ?? doc.sort),
    });
    for (const [index, sibling] of (order ?? []).entries())
      if (sibling !== doc && sibling.sort !== index * 10 + 10)
        await ctx.audit.update("doc", sibling, { sort: index * 10 + 10 });
    return docView(ctx, changed);
  },
});
/** Every page below `root`, parents first. */
async function docDescendants(ctx: RunContext, root: Doc) {
  const found: Doc[] = [];
  const seen = new Set([root.id]);
  let parents = [root.id];
  while (parents.length) {
    const children = await ctx.db
      .select()
      .from(s.doc)
      .where(inArray(s.doc.parentId, parents))
      .orderBy(s.doc.sort, s.doc.title);
    parents = [];
    for (const child of children) {
      if (seen.has(child.id)) continue;
      seen.add(child.id);
      found.push(child);
      parents.push(child.id);
    }
  }
  return found;
}
const docArchive = defineOp({
  name: "doc.archive",
  summary: "Archive a wiki document (children: its subpages too).",
  kind: "destructive",
  positional: ["slug"],
  input: z.strictObject({
    slug,
    children: z.boolean().optional().describe("Archive its subpages too."),
  }),
  async handler(ctx, { slug, children }) {
    const doc = await getDoc(ctx, slug);
    guardAgentPage(ctx.actor, doc);
    if (doc.archivedAt) return docView(ctx, doc);
    // The archive time says which pages were archived together (restore and
    // the Archiv list group by it), so it is never one another archive used.
    let at = stamp(ctx);
    while (
      await ctx.db.query.doc.findFirst({
        columns: { id: true },
        where: eq(s.doc.archivedAt, at),
      })
    )
      at = new Date(Date.parse(at) + 1).toISOString();
    const archived = await updateDoc(ctx, doc, { archivedAt: at });
    if (children)
      for (const child of await docDescendants(ctx, doc))
        if (!child.archivedAt)
          await ctx.audit.update("doc", child, { archivedAt: at });
    return archived;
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
      .orderBy(
        desc(s.docVersion.at),
        desc(s.docVersion.createdAt),
        desc(s.docVersion.id),
      )
      .limit(limit ?? 100);
  },
});
const docRestore = defineOp({
  name: "doc.restore",
  summary: "Restore a wiki version or unarchive a document.",
  kind: "write",
  positional: ["slug", "version"],
  input: z.strictObject({
    slug,
    version: recordId.optional().describe("Restore this version's text."),
  }),
  async handler(ctx, { slug, version }) {
    const doc = await getDoc(ctx, slug);
    if (!version) {
      if (!doc.archivedAt) return docView(ctx, doc);
      // Back under its parent, or to the top of its project when the
      // parent is gone or still archived.
      const parent = doc.parentId
        ? await ctx.db.query.doc.findFirst({
            columns: { archivedAt: true },
            where: eq(s.doc.id, doc.parentId),
          })
        : undefined;
      const restored = await updateDoc(ctx, doc, {
        archivedAt: null,
        ...(doc.parentId && (!parent || parent.archivedAt)
          ? { parentId: null }
          : {}),
      });
      // Subpages archived together with it come back with it.
      for (const child of await docDescendants(ctx, doc))
        if (child.archivedAt === doc.archivedAt)
          await ctx.audit.update("doc", child, { archivedAt: null });
      return restored;
    }
    const [row] = await ctx.db
      .select()
      .from(s.docVersion)
      .where(and(eq(s.docVersion.docId, doc.id), eq(s.docVersion.id, version)));
    const saved = found(row, "Document version");
    return updateDoc(ctx, doc, { title: saved.title, bodyMd: saved.bodyMd });
  },
});

export const projectOps = [
  list,
  get,
  create,
  update,
  status,
  archive,
  restore,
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
