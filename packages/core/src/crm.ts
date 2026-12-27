import {
  and,
  desc,
  eq,
  getTableColumns,
  inArray,
  isNull,
  notInArray,
  type SQL,
  sql,
} from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { z } from "zod";
import { requireAccess } from "./access.ts";
import { actAs, asServer } from "./acl/identity.ts";
import { actorHandle } from "./agent-handles.ts";
import { isAreaOn } from "./areas.ts";
import { type Db, deferredTransaction } from "./db/index.ts";
import {
  actor,
  crmContact as contact,
  crmInteractionKinds,
  crmStages,
  crmInteraction as interaction,
  meeting,
  project,
  task,
} from "./db/schema.ts";
import { forbidden, found, validation } from "./errors.ts";
import { liveMeeting, meetingVisible } from "./meetings/visibility.ts";
import { aiIdentity } from "./ops/ai-actor.ts";
import type { OpContext } from "./ops/define.ts";
import { noteMarks } from "./ops/draft-read.ts";
import { refreshContact } from "./ops/drafts.ts";
import {
  date,
  datetime,
  projectRef,
  recordId,
  searchLike,
  slug,
  workDay,
} from "./ops/fields.ts";
import { callOp } from "./ops/index.ts";
import { currentWriter } from "./ops/people.ts";
import { scrubSecrets } from "./relay.ts";
import { taskLabels, taskName } from "./task-keys.ts";
import { fieldLimits } from "./text-limits.ts";

const clean = (max: number) =>
  z
    .string()
    .trim()
    .max(max)
    .refine((v) => !v.includes("\0"))
    .transform(scrubSecrets);
const required = (max: number) => clean(max).pipe(z.string().min(1));
const optional = (max: number) =>
  clean(max)
    .transform((v) => v || null)
    .nullish();
const person = z
  .string()
  .trim()
  .transform((v) => v.replace(/^@/, "").toLowerCase())
  .pipe(slug);
const projectKey = z.string().trim().pipe(projectRef);
const day = date.refine((v) => !v.startsWith("0000-"));
const step = { nextStep: optional(300), nextStepOn: day.nullish() };
const fields = z.strictObject({
  name: required(160),
  company: optional(160),
  role: optional(120),
  email: optional(200),
  phone: optional(60),
  stage: z.enum(crmStages).optional(),
  valueCents: z.int().nonnegative().max(2147483647).nullish(),
  ...step,
  owner: person.nullish(),
  notes: optional(fieldLimits.crmText),
});
const create = fields.extend({ project: projectKey });
const update = fields
  .partial()
  .refine(
    (v) => Object.values(v).some((value) => value !== undefined),
    "Supply at least one field.",
  );
const filters = z.strictObject({
  project: projectKey.optional(),
  stage: z.enum(crmStages).optional(),
  q: clean(300).optional(),
  includeArchived: z.boolean().optional(),
});
const log = z.strictObject({
  contactId: recordId,
  kind: z.enum(crmInteractionKinds).default("meeting"),
  title: required(200),
  summary: optional(fieldLimits.crmText),
  occurredAt: datetime.optional(),
  meetingId: recordId.nullish(),
  advanceStage: z.boolean().optional(),
  ...step,
  /** From older clients: the next step, unless the contact has another. */
  createFollowUpTask: z
    .strictObject({
      title: required(200),
      dueOn: day.optional(),
      assignee: person.optional(),
    })
    .optional(),
});

function checkReader(ctx: OpContext) {
  if (ctx.actor.disabledAt || ctx.actor.removedAt)
    forbidden("This actor is disabled.");
  requireAccess(ctx, "crm", "read");
}

function write<T>(ctx: OpContext, run: (tx: OpContext) => Promise<T>) {
  return deferredTransaction(ctx.db, async (db, deferred) => {
    const current = await currentWriter(ctx, db, "crm", "write");
    if (current.actor.removedAt) forbidden("This actor is disabled.");
    const tx = {
      ...ctx,
      ...current,
      db,
      deferred,
      now: ctx.clock?.() ?? ctx.now,
    };
    return actAs(tx, () => run(tx));
  });
}

async function resolveProject(db: Db, key: string) {
  const [row] = await db
    .select({ id: project.id, slug: project.slug })
    .from(project)
    .where(
      and(
        recordId.safeParse(key).success
          ? eq(project.id, key)
          : eq(project.slug, key),
        isNull(project.archivedAt),
      ),
    );
  return found(row, "Project");
}
async function resolvePerson(db: Db, key: string) {
  const [row] = await db
    .select({ id: actor.id, handle: actor.handle })
    .from(actor)
    .where(
      and(
        recordId.safeParse(key).success ? eq(actor.id, key) : actorHandle(key),
        sql`not ${aiIdentity}`,
        isNull(actor.disabledAt),
        isNull(actor.removedAt),
      ),
    );
  return found(row, "Actor");
}

/** A contact's next step while it is still to be done. */
const stepTask = alias(task, "next_step_task");
const nextStep = sql<
  string | null
>`coalesce(${stepTask.title}, ${contact.nextStep})`;

function contacts(db: Db, where: SQL | undefined) {
  // One indexed scan per matching contact for both counts and the latest entry.
  const latest = db
    .select({
      occurredAt: interaction.occurredAt,
      title: interaction.title,
      total: sql<number>`count(*) over ()::int`.as("total"),
      meetings:
        sql<number>`(count(*) filter (where ${interaction.kind} = 'meeting') over ())::int`.as(
          "meetings",
        ),
    })
    .from(interaction)
    .where(
      and(
        eq(interaction.contactId, contact.id),
        eq(interaction.projectId, contact.projectId),
      ),
    )
    .orderBy(desc(interaction.occurredAt), desc(interaction.id))
    .limit(1)
    .as("latest");
  return db
    .select({
      ...getTableColumns(contact),
      nextStep,
      nextStepOn: sql<
        string | null
      >`coalesce(${stepTask.dueOn}::text, ${contact.nextStepOn})`,
      nextStepTask: stepTask.num,
      owner: { handle: actor.handle, name: actor.name },
      project: { slug: project.slug, name: project.name, color: project.color },
      interactionCount: sql<number>`coalesce(${latest.total},0)`,
      meetingCount: sql<number>`coalesce(${latest.meetings},0)`,
      lastInteractionAt: latest.occurredAt,
      lastInteractionTitle: latest.title,
    })
    .from(contact)
    .innerJoin(project, eq(project.id, contact.projectId))
    .leftJoin(actor, eq(actor.id, contact.ownerId))
    .leftJoin(
      stepTask,
      and(
        eq(stepTask.id, contact.nextTaskId),
        notInArray(stepTask.status, ["done", "trash"]),
      ),
    )
    .leftJoinLateral(latest, sql`true`)
    .where(and(isNull(project.archivedAt), where))
    .orderBy(desc(contact.updatedAt), desc(contact.id));
}

export async function listCrmContacts(
  ctx: OpContext,
  input: z.input<typeof filters> = {},
) {
  checkReader(ctx);
  const { project: key, stage, q, includeArchived } = filters.parse(input);
  const rows = await contacts(
    ctx.db,
    and(
      key
        ? eq(contact.projectId, (await resolveProject(ctx.db, key)).id)
        : undefined,
      stage ? eq(contact.stage, stage) : undefined,
      includeArchived ? undefined : isNull(contact.archivedAt),
      q
        ? searchLike(
            sql`concat_ws(' ', ${contact.name}, ${contact.company}, ${contact.role}, ${contact.email}, ${contact.phone}, ${nextStep}, ${contact.notes})`,
            q,
          )
        : undefined,
    ),
  );
  const pipeline = {
    byStage: {
      lead: 0,
      contacted: 0,
      meeting: 0,
      proposal: 0,
      won: 0,
      lost: 0,
    },
    totalValueCents: 0,
    openCount: 0,
    meetingCount: 0,
  };
  for (const row of rows) {
    pipeline.byStage[row.stage]++;
    pipeline.totalValueCents += row.valueCents ?? 0;
    if (row.stage !== "won" && row.stage !== "lost") pipeline.openCount++;
    pipeline.meetingCount += row.meetingCount;
  }
  const marks = await noteMarks(
    ctx,
    "contact",
    rows.map((r) => r.id),
  );
  const taskKey = await taskLabels(
    ctx.db,
    rows.map((row) => row.nextStepTask),
  );
  return {
    contacts: rows.map((row) => ({
      ...row,
      ...marks.get(row.id),
      ...(row.nextStepTask && { nextStepKey: taskKey(row.nextStepTask) }),
    })),
    pipeline,
  };
}

async function one(db: Db, id: string) {
  const [row] = await contacts(db, eq(contact.id, recordId.parse(id)));
  const contactRow = found(row, "Contact");
  return {
    ...contactRow,
    ...(contactRow.nextStepTask && {
      nextStepKey: await taskName(db, { num: contactRow.nextStepTask }),
    }),
  };
}

async function visibleMeetings(ctx: OpContext, projectId: string) {
  return (await isAreaOn(ctx.db, "meetings"))
    ? and(
        eq(meeting.projectId, projectId),
        liveMeeting,
        meetingVisible(ctx.actor.ownerId ?? ctx.actor.id),
      )
    : sql`false`;
}

function recentMeetings(db: Db, where: SQL | undefined) {
  return db
    .select({
      id: meeting.id,
      title: meeting.title,
      startedAt: meeting.startedAt,
      endedAt: meeting.endedAt,
      provider: meeting.provider,
    })
    .from(meeting)
    .where(where)
    .orderBy(desc(meeting.startedAt), desc(meeting.id))
    .limit(50);
}

function history(db: Db, visible: SQL | undefined, where: SQL | undefined) {
  // Select links through the joins. A meeting can later be moved, hidden or deleted.
  return db
    .select({
      ...getTableColumns(interaction),
      contactName: contact.name,
      meetingId: meeting.id,
      meetingTitle: meeting.title,
      taskId: task.id,
      taskNum: task.num,
      author: { handle: actor.handle, name: actor.name, kind: actor.kind },
    })
    .from(interaction)
    .innerJoin(
      contact,
      and(
        eq(contact.id, interaction.contactId),
        eq(contact.projectId, interaction.projectId),
      ),
    )
    .leftJoin(meeting, and(eq(meeting.id, interaction.meetingId), visible))
    .leftJoin(
      task,
      and(
        eq(task.id, interaction.taskId),
        eq(task.projectId, interaction.projectId),
        isNull(task.trashedAt),
      ),
    )
    .leftJoin(actor, eq(actor.id, interaction.actorId))
    .where(where)
    .orderBy(desc(interaction.occurredAt), desc(interaction.id));
}

export async function getCrmContact(ctx: OpContext, id: string) {
  checkReader(ctx);
  const row = await one(ctx.db, id);
  const visible = await visibleMeetings(ctx, row.projectId);
  const [interactions, meetings] = await Promise.all([
    history(ctx.db, visible, eq(interaction.contactId, row.id)),
    recentMeetings(ctx.db, visible),
  ]);
  const marks = await noteMarks(ctx, "contact", [id]);
  const key = await taskLabels(
    ctx.db,
    interactions.map((e) => e.taskNum),
  );
  return {
    contact: { ...row, ...marks.get(id) },
    interactions: interactions.map((e) => ({
      ...e,
      ...(e.taskNum && { taskKey: key(e.taskNum) }),
    })),
    meetings,
  };
}

/**
 * Sets a contact's next step: one open task that the contact links to and
 * reads its words and day from, so finishing the task clears the step. New
 * words change that task. After something happened (`replace`) they are a new
 * task, and the old one goes to the trash.
 */
async function setNextStep(
  tx: OpContext,
  id: string,
  patch: { nextStep?: string | null; nextStepOn?: string | null },
  { assignee, replace }: { assignee?: string; replace?: boolean } = {},
) {
  if (patch.nextStep === undefined && patch.nextStepOn === undefined) return;
  const { db, now } = tx;
  const row = await one(db, id);
  const title = patch.nextStep === undefined ? row.nextStep : patch.nextStep;
  if (title && row.archivedAt)
    validation("Restore the contact before setting a next step.");
  const open = row.nextStepTask
    ? await db.query.task.findFirst({ where: eq(task.num, row.nextStepTask) })
    : undefined;
  const reworded = title !== row.nextStep;
  // A step that comes after another does not inherit its day.
  const dueOn =
    replace && reworded ? (patch.nextStepOn ?? null) : patch.nextStepOn;
  // An agent may reword its own draft. Anything else fails the whole write.
  if (
    open &&
    reworded &&
    tx.actor.kind === "agent" &&
    !(title && open.status === "draft" && open.creatorId === tx.actor.id)
  ) {
    const ref = await taskName(db, open);
    forbidden(
      `Only a person can replace this contact's next step, ${ref}. Nothing was saved.`,
      `Leave the next step out, or suggest new words with task.update on ${ref}. Once ${ref} is done you can set the next one.`,
    );
  }
  let next: { id: string; num: number; title: string } | undefined;
  if (open && title && !(replace && reworded && tx.actor.kind === "human")) {
    next = open;
    const moved = dueOn !== undefined && dueOn !== open.dueOn;
    if (reworded || moved)
      next = await callOp(tx, "task.update", { id: open.num, title, dueOn });
    if (
      moved &&
      open.assigneeId &&
      open.status !== "draft" &&
      open.status !== "review"
    )
      await callOp(tx, "todo.plan", {
        id: open.num,
        on: workDay(tx, dueOn),
      });
  } else {
    if (open)
      await callOp(tx, "task.status", { id: open.num, status: "trash" });
    if (title)
      next = await callOp({ ...tx, contactStep: true }, "task.create", {
        title,
        project: row.project.slug,
        dueOn: dueOn === undefined ? row.nextStepOn : dueOn,
        // Its own person asked for it; a colleague still accepts it first.
        confirmed: tx.actor.kind === "agent" || undefined,
        assignee: assignee
          ? (await resolvePerson(db, assignee)).handle
          : await stepAssignee(tx, row.ownerId),
      });
  }
  await db
    .update(contact)
    .set({
      nextTaskId: next?.id ?? null,
      nextStep: null,
      nextStepOn: next ? null : dueOn,
      updatedAt: now,
    })
    .where(eq(contact.id, id));
  return next;
}

/** The contact's owner, else whoever typed the step (for an agent, its person). */
async function stepAssignee(
  { db, actor: writer }: OpContext,
  ownerId: string | null,
) {
  const typed = (writer.kind === "agent" ? writer.ownerId : null) ?? writer.id;
  const [person] = await db
    .select({ handle: actor.handle })
    .from(actor)
    .where(
      and(
        inArray(actor.id, ownerId ? [ownerId, typed] : [typed]),
        isNull(actor.disabledAt),
        isNull(actor.removedAt),
      ),
    )
    .orderBy(desc(eq(actor.id, ownerId ?? typed)))
    .limit(1);
  return (person ?? writer).handle;
}

export async function createCrmContact(
  ctx: OpContext,
  input: z.input<typeof create>,
) {
  const {
    project: key,
    owner,
    nextStep,
    nextStepOn,
    ...values
  } = create.parse(input);
  return write(ctx, async (tx) => {
    const { db, actor, now } = tx;
    const project = await resolveProject(db, key);
    const [row] = await db
      .insert(contact)
      .values({
        ...values,
        projectId: project.id,
        ownerId: owner ? (await resolvePerson(db, owner)).id : null,
        createdBy: actor.id,
        createdAt: now,
        updatedAt: now,
      })
      .returning({ id: contact.id });
    await setNextStep(tx, row.id, { nextStep, nextStepOn });
    return one(db, row.id);
  });
}

export async function updateCrmContact(
  ctx: OpContext,
  id: string,
  patch: z.input<typeof update>,
) {
  const { owner, nextStep, nextStepOn, ...values } = update.parse(patch);
  return write(ctx, async (tx) => {
    const { db, now } = tx;
    const row = await one(db, id);
    const ownerId = owner ? (await resolvePerson(db, owner)).id : owner;
    await db
      .update(contact)
      .set({ ...values, ownerId, updatedAt: now })
      .where(eq(contact.id, row.id));
    if (values.notes !== undefined)
      await asServer(db, () =>
        refreshContact(db, row.id, values.notes ?? null),
      );
    await setNextStep(tx, row.id, { nextStep, nextStepOn });
    return one(db, row.id);
  });
}

export async function archiveCrmContact(
  ctx: OpContext,
  id: string,
  archived: boolean,
) {
  z.boolean().parse(archived);
  return write(ctx, async (tx) => {
    if (archived) requireAccess(tx, "crm.archive", "destructive");
    const { db, now } = tx;
    const row = await one(db, id);
    await db
      .update(contact)
      .set({ archivedAt: archived ? now : null, updatedAt: now })
      .where(eq(contact.id, row.id));
    return one(db, row.id);
  });
}

export async function logCrmInteraction(
  ctx: OpContext,
  input: z.input<typeof log>,
) {
  const {
    contactId,
    occurredAt,
    createFollowUpTask: follow,
    advanceStage,
    nextStep,
    nextStepOn,
    ...values
  } = log.parse(input);
  const followOn =
    follow?.dueOn ?? (nextStep === undefined ? nextStepOn : undefined);
  const occurred = occurredAt ? new Date(occurredAt) : undefined;
  if (occurred) {
    const year = occurred.getUTCFullYear();
    if (!(year >= 1 && year <= 9999))
      validation("occurredAt must fall within UTC years 0001 through 9999.");
  }
  return write(ctx, async (tx) => {
    const { db, now } = tx;
    const row = await one(db, contactId);
    if (row.archivedAt)
      validation("Restore the contact before logging an interaction.");
    if (values.meetingId) {
      const [linked] = await db
        .select({ id: meeting.id })
        .from(meeting)
        .where(
          and(
            eq(meeting.id, values.meetingId),
            await visibleMeetings(tx, row.projectId),
          ),
        );
      found(linked, "Meeting");
    }
    if (nextStepOn && !nextStep && !follow && !row.nextStep)
      validation("Name the next step for that day.");
    let task: { id: string; num: number; title: string } | undefined;
    if (
      follow &&
      (nextStep !== undefined ||
        (row.nextStep && row.nextStep !== follow.title))
    )
      task = await callOp({ ...tx, contactStep: true }, "task.create", {
        ...follow,
        dueOn: followOn,
        project: row.project.slug,
        assignee: follow.assignee
          ? (await resolvePerson(db, follow.assignee)).handle
          : undefined,
      });
    else if (follow)
      task = await setNextStep(
        tx,
        row.id,
        { nextStep: follow.title, nextStepOn: followOn },
        { assignee: follow.assignee },
      );
    if (nextStep !== undefined || !follow)
      task =
        (await setNextStep(
          tx,
          row.id,
          { nextStep, nextStepOn },
          { replace: true },
        )) ?? task;
    const [entry] = await db
      .insert(interaction)
      .values({
        ...values,
        contactId,
        projectId: row.projectId,
        taskId: task?.id,
        actorId: tx.actor.id,
        occurredAt: occurred ?? now,
        createdAt: now,
      })
      .returning();
    const advance =
      values.kind === "meeting" &&
      advanceStage !== false &&
      (row.stage === "lead" || row.stage === "contacted");
    await db
      .update(contact)
      .set({ updatedAt: now, stage: advance ? "meeting" : undefined })
      .where(eq(contact.id, contactId));
    return {
      interaction: entry,
      ...(task && { task: { ...task, key: await taskName(tx.db, task) } }),
    };
  });
}
