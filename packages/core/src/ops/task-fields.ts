/**
 * Custom task fields of this fork: fields people and agents add per project,
 * beside the author's built-in ones. A value belongs to a task and a field; a
 * task shows the fields of the project it is in now, and values of a project
 * it left stay stored until it returns.
 */
import { and, asc, eq, inArray, isNull, or, type SQL, sql } from "drizzle-orm";
import { z } from "zod";
import { refuseHiddenValues } from "../acl/fields.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import {
  projectGrouping,
  taskField,
  taskFieldKinds,
  taskFieldValue,
} from "../db/schema-ours.ts";
import { conflict, forbidden, OpError, validation } from "../errors.ts";
import { taskFieldLimits } from "../task-field-limits.ts";
import { taskNames } from "../task-keys.ts";
import {
  defineOp,
  idempotencyKey,
  type OpContext,
  type RunContext,
} from "./define.ts";
import type { Deletion } from "./deletion.ts";
import { getProject, human, projectRef, stamp, type Task } from "./fields.ts";
import { rejectCredential } from "./request-text.ts";

export { taskFieldLimits };

type Field = typeof taskField.$inferSelect;
type Project = typeof s.project.$inferSelect;
export type FieldValue = string | number | boolean | null;
type Values = Record<string, FieldValue>;

/** A NUL or half a surrogate pair: PostgreSQL refuses both. */
const unstorable = /[\0\p{Surrogate}]/u;
const decimal = /^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i;
const line = (max: number) =>
  z
    .string()
    .trim()
    .min(1)
    .max(max)
    .regex(/^[^\r\n]+$/, "Use one line without line breaks.")
    .refine(
      (text) => !unstorable.test(text),
      "This has characters that cannot be stored.",
    );
const fieldName = line(taskFieldLimits.name)
  // Values are kept by name in plain objects, which have these already.
  .refine((name) => !(name in {}), "Choose another name for the field.")
  .describe("Field name.");
const fieldRef = z.string().trim().min(1).max(taskFieldLimits.name);
const field = fieldRef.describe("Field name or UUID.");
const key = (name: string) => name.trim().toLowerCase();
const distinct = (values: string[]) =>
  new Set(values.map(key)).size === values.length;
const choice = line(taskFieldLimits.choice);
const choices = z
  .array(choice)
  .min(1)
  .max(taskFieldLimits.choices)
  .refine(distinct, "Choices must be distinct.");
const scalar = z.union([z.string(), z.number(), z.boolean(), z.null()]);
const bound = z.union([z.string(), z.number()]).optional();

/** Input of task.create and task.update. */
export const customFields = z
  .record(fieldRef, scalar)
  .optional()
  .describe("Own fields of the project by name; null clears.");

/** Input of task.list. */
export const taskFieldFilter = {
  customFields: z
    .record(
      fieldRef,
      z.union([scalar, z.strictObject({ from: bound, to: bound })]),
    )
    .optional()
    .describe("By value; null: not set. Number, date: {from, to}."),
  sortField: fieldRef.optional().describe("Own field to sort by."),
  descending: z.boolean().optional().describe("Reverse sortField."),
};
type Filter = z.output<z.ZodObject<typeof taskFieldFilter>>;

const list = (values: string[]) => values.join(", ");
const fieldsOf = (db: Db, projectId: string) =>
  db
    .select()
    .from(taskField)
    .where(eq(taskField.projectId, projectId))
    .orderBy(asc(taskField.sort), asc(taskField.createdAt), asc(taskField.id));

function pick(fields: Field[], ref: string, project: Project) {
  const found = fields.find(
    (row) => row.id === ref || key(row.name) === key(ref),
  );
  if (found) return found;
  const names = fields.filter((row) => !row.archivedAt).map(({ name }) => name);
  throw new OpError(
    "not_found",
    names.length
      ? `Project ${project.slug} has no field "${ref}". Its fields: ${list(names)}.`
      : `Project ${project.slug} has no field "${ref}" and no other fields.`,
    "Read field.list, or add the field with field.add.",
  );
}

/** The stored text for a value, or null when it clears the field. */
function stored(ctx: OpContext, field: Field, raw: FieldValue) {
  if (raw === null || raw === "") return null;
  const text = String(raw).trim();
  switch (field.kind) {
    case "text": {
      const length = Array.from(text).length;
      if (length > taskFieldLimits.text)
        validation(
          `${field.name} is too long: ${length}/${taskFieldLimits.text} characters.`,
        );
      if (unstorable.test(text))
        validation(`${field.name} has characters that cannot be stored.`);
      if (ctx.actor.kind === "agent") rejectCredential(text, field.name);
      return text || null;
    }
    case "number":
      if (!decimal.test(text) || !Number.isFinite(Number(text)))
        validation(`${field.name} takes a number, for example 12.5.`);
      // Beyond this, digits would change without a word.
      if (Math.abs(Number(text)) > Number.MAX_SAFE_INTEGER)
        validation(
          `${text.slice(0, 40)} is too large for ${field.name}. Use a text field for long digits.`,
        );
      return String(Number(text));
    case "date":
      if (!z.iso.date().safeParse(text).success)
        validation(
          `${field.name} takes a calendar date, for example 2027-03-31.`,
        );
      return text;
    case "choice": {
      const match = field.choices?.find((item) => key(item) === key(text));
      if (match === undefined)
        validation(
          `"${text.slice(0, taskFieldLimits.choice)}" is not a choice of ${field.name}. Choose one of: ${list(field.choices ?? [])}.`,
          "field.update changes the choices.",
        );
      return match;
    }
    case "checkbox":
      if (text !== "true" && text !== "false")
        validation(`${field.name} is a tick box and takes true or false.`);
      // Not ticked and never touched are the same: no row.
      return text === "true" ? text : null;
  }
}

function shown(kind: Field["kind"], value: string): FieldValue {
  if (kind === "number") return Number(value);
  return kind === "checkbox" ? true : value;
}
const row = (field: Field, value: string) => ({
  value,
  number: field.kind === "number" ? Number(value) : null,
});

/** Sets and clears values on a task, inside the operation that edits it. */
export async function saveTaskFields(
  ctx: RunContext,
  task: Task,
  input: Values | undefined,
) {
  const entries = Object.entries(input ?? {});
  if (!entries.length) return;
  if (!task.projectId)
    validation(
      "Only a task in a project has custom fields.",
      "Set the task's project, or leave customFields out.",
    );
  const [project] = await ctx.db
    .select()
    .from(s.project)
    .where(eq(s.project.id, task.projectId));
  const fields = await fieldsOf(ctx.db, project.id);
  const current = new Map(
    (
      await ctx.db
        .select()
        .from(taskFieldValue)
        .where(eq(taskFieldValue.taskId, task.id))
    ).map((item) => [item.fieldId, item]),
  );
  const wanted = new Map(
    entries.map(([name, raw]) => {
      const field = pick(fields, name, project);
      if (field.archivedAt)
        conflict(
          `The field "${field.name}" is archived.`,
          "Bring it back with field.restore.",
        );
      return [field, stored(ctx, field, raw)] as const;
    }),
  );
  const before: [string, FieldValue][] = [];
  const after: [string, FieldValue][] = [];
  for (const [field, value] of wanted) {
    const old = current.get(field.id);
    if ((old?.value ?? null) === value) continue;
    before.push([field.name, old ? shown(field.kind, old.value) : null]);
    after.push([field.name, value === null ? null : shown(field.kind, value)]);
    if (value === null) {
      if (old) await ctx.audit.remove("task_field_value", old);
    } else if (old)
      await ctx.audit.update("task_field_value", old, row(field, value));
    else
      await ctx.audit.insert("task_field_value", {
        taskId: task.id,
        fieldId: field.id,
        ...row(field, value),
      });
  }
  if (after.length)
    ctx.audit.annotate("task", task.id, {
      before: { customFields: Object.fromEntries(before) },
      after: { customFields: Object.fromEntries(after) },
    });
}

/** The set values of a page of tasks, by task, with one query. */
export async function readTaskFields(db: Db, taskIds: string[]) {
  const byTask = new Map<string, { customFields?: Values }>();
  if (!taskIds.length) return byTask;
  const rows = await db
    .select({
      taskId: taskFieldValue.taskId,
      name: taskField.name,
      kind: taskField.kind,
      value: taskFieldValue.value,
    })
    .from(taskFieldValue)
    .innerJoin(s.task, eq(s.task.id, taskFieldValue.taskId))
    .innerJoin(
      taskField,
      and(
        eq(taskField.id, taskFieldValue.fieldId),
        eq(taskField.projectId, s.task.projectId),
        isNull(taskField.archivedAt),
      ),
    )
    .where(inArray(taskFieldValue.taskId, taskIds))
    .orderBy(asc(taskField.sort), asc(taskField.createdAt), asc(taskField.id));
  const entries = new Map<string, [string, FieldValue][]>();
  for (const { taskId, name, kind, value } of rows)
    entries.set(taskId, [
      ...(entries.get(taskId) ?? []),
      [name, shown(kind, value)],
    ]);
  for (const [taskId, values] of entries)
    byTask.set(taskId, { customFields: Object.fromEntries(values) });
  return byTask;
}

/** Every field of a task's project with its value, empty ones too. */
export async function taskFieldsOf(
  db: Db,
  task: Pick<Task, "id" | "projectId">,
): Promise<{ customFields?: Values }> {
  if (!task.projectId) return {};
  const fields = (await fieldsOf(db, task.projectId)).filter(
    ({ archivedAt }) => !archivedAt,
  );
  if (!fields.length) return {};
  const values = (await readTaskFields(db, [task.id])).get(
    task.id,
  )?.customFields;
  return {
    customFields: Object.fromEntries(
      fields.map(({ name, kind }) => [
        name,
        values?.[name] ?? (kind === "checkbox" ? false : null),
      ]),
    ),
  };
}

/** The condition and order that task.list's own-field inputs ask for. */
export async function taskFieldQuery(
  ctx: OpContext,
  input: Filter & { subprojects?: boolean },
  project: Project | undefined,
): Promise<{ where?: SQL; order: SQL[] }> {
  const wanted = Object.entries(input.customFields ?? {});
  if (input.descending !== undefined && !input.sortField)
    validation("descending needs sortField.");
  if (!wanted.length && !input.sortField) return { order: [] };
  const fields = (
    await ctx.db
      .select({ field: taskField })
      .from(taskField)
      .innerJoin(s.project, eq(s.project.id, taskField.projectId))
      .where(
        and(
          isNull(taskField.archivedAt),
          project
            ? or(
                eq(taskField.projectId, project.id),
                input.subprojects
                  ? and(
                      eq(s.project.parentId, project.id),
                      isNull(s.project.archivedAt),
                    )
                  : undefined,
              )
            : undefined,
        ),
      )
      .orderBy(asc(taskField.sort))
  ).map((item) => item.field);
  const named = (name: string) => {
    const matches = fields.filter(
      (item) => item.id === name || key(item.name) === key(name),
    );
    if (matches.length) return matches;
    const names = [...new Set(fields.map((item) => item.name))];
    throw new OpError(
      "not_found",
      `No field "${name}" ${project ? `in project ${project.slug}` : "in any project"}. ${names.length ? `Fields: ${list(names)}.` : "There are no fields yet."}`,
      "Read field.list for names and choices.",
    );
  };
  const conditions = wanted.map(([name, raw]) => {
    const matches: SQL[] = [];
    let refused: unknown;
    // Projects may use one name for different kinds: the value has to suit one.
    for (const item of named(name)) {
      try {
        const match = matching(ctx, item, raw);
        matches.push(
          sql`(${s.task.projectId} = ${item.projectId} and ${match})`,
        );
      } catch (error) {
        if (!(error instanceof OpError)) throw error;
        refused ??= error;
      }
    }
    if (!matches.length) throw refused;
    return or(...matches);
  });
  const order: SQL[] = [];
  if (input.sortField) {
    const ids = named(input.sortField).map(({ id }) => id);
    const of = (value: SQL) => sql`(
      select ${value} from ${taskFieldValue}
      join ${taskField} on ${taskField.id} = ${taskFieldValue.fieldId}
      where ${taskFieldValue.taskId} = ${s.task.id}
        and ${taskField.projectId} = ${s.task.projectId}
        and ${inArray(taskField.id, ids)})`;
    const direction = input.descending ? sql`desc` : sql`asc`;
    order.push(
      // Numbers by size and choices by their place in the list, then text.
      sql`${of(sql`coalesce(${taskFieldValue.number}, array_position(${taskField.choices}, ${taskFieldValue.value})::float8)`)} ${direction} nulls last`,
      sql`${of(sql`lower(${taskFieldValue.value})`)} ${direction} nulls last`,
    );
  }
  return { where: and(...conditions), order };
}

function matching(
  ctx: OpContext,
  field: Field,
  raw: FieldValue | { from?: string | number; to?: string | number },
): SQL {
  const has = (condition?: SQL) => sql`exists (
    select 1 from ${taskFieldValue}
    where ${and(sql`${taskFieldValue.taskId} = ${s.task.id}`, eq(taskFieldValue.fieldId, field.id), condition)})`;
  if (raw !== null && typeof raw === "object") {
    if (field.kind !== "number" && field.kind !== "date")
      validation(`${field.name} takes one value, not from and to.`);
    const edge = (value: string | number | undefined, sign: SQL) => {
      const text = value === undefined ? null : stored(ctx, field, value);
      if (text === null) return undefined;
      return field.kind === "number"
        ? sql`${taskFieldValue.number} ${sign} ${Number(text)}::float8`
        : sql`${taskFieldValue.value} ${sign} ${text}`;
    };
    const range = and(edge(raw.from, sql`>=`), edge(raw.to, sql`<=`));
    if (!range) validation(`${field.name}: give from, to or both.`);
    return has(range);
  }
  const value = stored(ctx, field, raw);
  if (value === null) return sql`not ${has()}`;
  return has(
    field.kind === "text"
      ? sql`position(lower(${value}) in lower(${taskFieldValue.value})) > 0`
      : eq(taskFieldValue.value, value),
  );
}

/** Values and fields leave with their task or project, and undo restores them. */
export async function planTaskFieldRemoval(
  ctx: RunContext,
  plan: Deletion,
  taskIds: string[],
  projectIds: string[],
) {
  const fields = await ctx.db
    .select()
    .from(taskField)
    .where(inArray(taskField.projectId, projectIds));
  await refuseHiddenValues(
    ctx.db,
    sql`(v.task_id = any(${sql.param(`{${taskIds}}`)}::uuid[]) or v.field_id = any(${sql.param(`{${fields.map(({ id }) => id)}}`)}::uuid[]))`,
  );
  const values = await ctx.db
    .select()
    .from(taskFieldValue)
    .where(
      or(
        inArray(taskFieldValue.taskId, taskIds),
        inArray(
          taskFieldValue.fieldId,
          fields.map(({ id }) => id),
        ),
      ),
    );
  plan.remove("task_field_value", values);
  plan.remove(
    "project_grouping",
    await ctx.db
      .select()
      .from(projectGrouping)
      .where(inArray(projectGrouping.projectId, projectIds)),
  );
  plan.remove("task_field", fields, ({ name }) => name);
}

const view = (field: Field, project: string) => ({
  id: field.id,
  project,
  name: field.name,
  kind: field.kind,
  choices: field.choices,
  archivedAt: field.archivedAt,
});

/** Files a change to the fields under their project, for its history and live updates. */
async function touchProject(ctx: RunContext, project: Project) {
  await ctx.audit.update("project", project, { lastActivityAt: stamp(ctx) });
}
const annotate = (
  ctx: RunContext,
  project: Project,
  before: s.Snapshot,
  after: s.Snapshot,
) =>
  ctx.audit.annotate("project", project.id, {
    before: { taskField: before },
    after: { taskField: after },
  });

const fieldList = defineOp({
  name: "field.list",
  summary: "List custom task fields with their choices.",
  kind: "read",
  positional: ["project"],
  input: z.strictObject({
    project: projectRef
      .optional()
      .describe("Project slug. Omit for every open project."),
    archived: z.boolean().optional().describe("Include archived fields."),
  }),
  async handler(ctx, input) {
    const project = input.project
      ? await getProject(ctx, input.project)
      : undefined;
    const rows = await ctx.db
      .select({ field: taskField, slug: s.project.slug })
      .from(taskField)
      .innerJoin(s.project, eq(s.project.id, taskField.projectId))
      .where(
        and(
          project
            ? eq(taskField.projectId, project.id)
            : isNull(s.project.archivedAt),
          input.archived ? undefined : isNull(taskField.archivedAt),
        ),
      )
      .orderBy(
        s.project.sort,
        s.project.slug,
        asc(taskField.sort),
        asc(taskField.createdAt),
        asc(taskField.id),
      );
    return rows.map((item) => view(item.field, item.slug));
  },
});

function roomFor(fields: Field[]) {
  if (
    fields.filter(({ archivedAt }) => !archivedAt).length >=
    taskFieldLimits.fields
  )
    conflict(
      `A project has at most ${taskFieldLimits.fields} fields.`,
      "Archive one with field.archive first.",
    );
}

function nameFree(fields: Field[], name: string, self?: Field) {
  const holder = fields.find(
    (item) => item.id !== self?.id && key(item.name) === key(name),
  );
  if (holder)
    conflict(
      holder.archivedAt
        ? `An archived field is called "${holder.name}".`
        : `The project already has a field "${holder.name}".`,
      holder.archivedAt
        ? "Bring it back with field.restore, or choose another name."
        : "Use it, or choose another name.",
    );
}

const add = defineOp({
  name: "field.add",
  summary: "Add a custom field to a project's tasks. Check field.list first.",
  kind: "write",
  positional: ["project", "name", "kind"],
  input: z.strictObject({
    idempotencyKey: idempotencyKey.optional(),
    project: projectRef,
    name: fieldName,
    kind: z
      .enum(taskFieldKinds)
      .describe("Kind of value. It cannot change later."),
    choices: choices.optional().describe("The choices of a choice field."),
  }),
  async handler(ctx, input) {
    const project = await getProject(ctx, input.project);
    if (input.kind === "choice" && !input.choices)
      validation("A choice field needs choices.");
    if (input.kind !== "choice" && input.choices)
      validation("Only a choice field has choices.");
    const fields = await fieldsOf(ctx.db, project.id);
    nameFree(fields, input.name);
    roomFor(fields);
    if (fields.length >= taskFieldLimits.total)
      conflict(
        `A project has at most ${taskFieldLimits.total} fields with the archived ones.`,
        "Restore and rename an archived field instead.",
      );
    await touchProject(ctx, project);
    const created = await ctx.audit.insert("task_field", {
      projectId: project.id,
      name: input.name,
      kind: input.kind,
      choices: input.choices ?? null,
      sort: Math.max(-1, ...fields.map(({ sort }) => sort)) + 1,
    });
    annotate(ctx, project, {}, { name: created.name, kind: created.kind });
    return view(created, project.slug);
  },
});

const update = defineOp({
  name: "field.update",
  mcp: "code-only",
  summary: "Rename or move a custom field, or change its choices.",
  kind: "write",
  positional: ["project", "field"],
  input: z.strictObject({
    project: projectRef,
    field,
    newName: fieldName.optional().describe("New field name."),
    position: z
      .number()
      .int()
      .min(1)
      .max(taskFieldLimits.fields)
      .optional()
      .describe("Place in the project's list of fields, from 1."),
    choices: choices.optional().describe("All choices in their new order."),
    renameChoices: z
      .record(choice, choice)
      .optional()
      .describe(
        "Old to new choice names; tasks keep the choice. Applied before choices.",
      ),
    clearRemoved: z
      .boolean()
      .optional()
      .describe("Clear tasks that use a choice this removes."),
  }),
  async handler(ctx, input) {
    const project = await getProject(ctx, input.project);
    const fields = await fieldsOf(ctx.db, project.id);
    const field = pick(fields, input.field, project);
    if (
      field.kind !== "choice" &&
      (input.choices || input.renameChoices || input.clearRemoved)
    )
      validation(`${field.name} is a ${field.kind} field without choices.`);
    if (input.newName) nameFree(fields, input.newName, field);
    if (input.position && field.archivedAt)
      conflict("Restore the field before moving it.");
    const renamed = new Map(
      Object.entries(input.renameChoices ?? {}).map(([from, to]) => {
        const old = field.choices?.find((item) => key(item) === key(from));
        if (old === undefined)
          validation(
            `"${from}" is not a choice of ${field.name}. Its choices: ${list(field.choices ?? [])}.`,
          );
        return [old, to] as const;
      }),
    );
    // With a full list of choices, a renamed one may take a removed one's name.
    const taken = new Set(input.choices && [...renamed.values()].map(key));
    const kept = field.choices?.map(
      (item) => renamed.get(item) ?? (taken.has(key(item)) ? null : item),
    );
    const names = kept?.filter((item) => item !== null);
    if (names && !distinct(names))
      validation("Two choices would have the same name.");
    const next = input.choices ?? names ?? null;
    const removed: string[] = [];
    // What each stored value becomes: a new name, or nothing.
    const moves = new Map<string, string | null>();
    for (const [index, old] of (field.choices ?? []).entries()) {
      const name = kept?.[index] ?? null;
      if (name === null || !next?.includes(name)) {
        removed.push(name ?? old);
        moves.set(old, null);
      } else if (name !== old) moves.set(old, name);
    }
    if (moves.size)
      await refuseHiddenValues(
        ctx.db,
        sql`v.field_id = ${field.id} and v.value in ${[...moves.keys()]}`,
      );
    const used = moves.size
      ? await ctx.db
          .select({ value: taskFieldValue, num: s.task.num })
          .from(taskFieldValue)
          .innerJoin(s.task, eq(s.task.id, taskFieldValue.taskId))
          .where(
            and(
              eq(taskFieldValue.fieldId, field.id),
              inArray(taskFieldValue.value, [...moves.keys()]),
            ),
          )
          .orderBy(s.task.num)
      : [];
    const losing = used.filter(({ value }) => moves.get(value.value) === null);
    if (losing.length && !input.clearRemoved)
      conflict(
        `${losing.length} tasks use a choice this removes (${list(removed)}): ${list(await taskNames(ctx.db, losing.slice(0, 5)))}${losing.length > 5 ? " and more" : ""}.`,
        "Rename the choice with renameChoices, or send clearRemoved: true to clear it on these tasks.",
      );
    await touchProject(ctx, project);
    for (const { value } of used) {
      const name = moves.get(value.value);
      if (name)
        await ctx.audit.update("task_field_value", value, { value: name });
      else await ctx.audit.remove("task_field_value", value);
    }
    const changed = await ctx.audit.update("task_field", field, {
      name: input.newName ?? field.name,
      choices: next,
    });
    if (input.position) {
      const order = fields.filter(
        (item) => !item.archivedAt && item.id !== field.id,
      );
      order.splice(input.position - 1, 0, changed);
      for (const [sort, item] of order.entries())
        if (item.sort !== sort)
          await ctx.audit.update("task_field", item, { sort });
    }
    annotate(
      ctx,
      project,
      { name: field.name, choices: field.choices },
      { name: changed.name, choices: changed.choices },
    );
    return view(changed, project.slug);
  },
});

const archive = defineOp({
  name: "field.archive",
  summary: "Hide a custom field and its values. field.restore brings it back.",
  kind: "destructive",
  positional: ["project", "field"],
  input: z.strictObject({ project: projectRef, field }),
  handler: (ctx, input) => setArchived(ctx, input, true),
});
const restore = defineOp({
  name: "field.restore",
  mcp: "code-only",
  summary: "Bring back an archived custom field with its values.",
  kind: "write",
  positional: ["project", "field"],
  input: z.strictObject({ project: projectRef, field }),
  handler: (ctx, input) => setArchived(ctx, input, false),
});
async function setArchived(
  ctx: RunContext,
  input: { project: string; field: string },
  archived: boolean,
) {
  const project = await getProject(ctx, input.project);
  const fields = await fieldsOf(ctx.db, project.id);
  const field = pick(fields, input.field, project);
  if (!!field.archivedAt === archived) return view(field, project.slug);
  if (!archived) roomFor(fields);
  await touchProject(ctx, project);
  const changed = await ctx.audit.update("task_field", field, {
    archivedAt: archived ? stamp(ctx) : null,
  });
  annotate(ctx, project, { name: field.name }, { name: field.name });
  return view(changed, project.slug);
}

/** Only the signed-in app changes the layout. Values still use task.update. */
const group = defineOp({
  name: "field.group",
  kind: "write",
  mcp: "code-only",
  summary: "Group a project by a choice field, or clear the grouping.",
  input: z.strictObject({
    project: projectRef,
    field: z.union([
      z.uuid(),
      z.strictObject({ name: fieldName, choices }),
      z.null(),
    ]),
  }),
  async handler(ctx, input) {
    human(ctx);
    if (ctx.via !== "ui" && !ctx.app) forbidden("Sign in to group a project.");
    const project = await getProject(ctx, input.project);
    const [current] = await ctx.db
      .select()
      .from(projectGrouping)
      .where(eq(projectGrouping.projectId, project.id));
    const fields = await fieldsOf(ctx.db, project.id);
    const previous = fields.find((item) => item.id === current?.fieldId);
    const field =
      input.field === null
        ? null
        : typeof input.field === "string"
          ? fields.find((item) => item.id === input.field)
          : await add.run(ctx, {
              project: project.slug,
              kind: "choice",
              ...input.field,
            });
    if (field !== null && (field?.kind !== "choice" || field.archivedAt))
      validation("Choose an active choice field of this project.");
    if (field?.id === current?.fieldId) return { field: field?.id ?? null };
    if (!input.field || typeof input.field === "string")
      await touchProject(ctx, project);
    if (current && !field) await ctx.audit.remove("project_grouping", current);
    if (field) {
      if (current)
        await ctx.audit.update("project_grouping", current, {
          fieldId: field.id,
        });
      else
        await ctx.audit.insert("project_grouping", {
          projectId: project.id,
          fieldId: field.id,
        });
    }
    annotate(
      ctx,
      project,
      { name: previous?.name ?? null },
      { name: field?.name ?? null },
    );
    return { field: field?.id ?? null };
  },
});

export const taskFieldOps = [
  fieldList,
  add,
  update,
  archive,
  restore,
  group,
] as const;
