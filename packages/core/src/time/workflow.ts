import { and, desc, eq, isNotNull, isNull, max, sum } from "drizzle-orm";
import { z } from "zod";
import * as s from "../db/schema.ts";
import { conflict, found, validation } from "../errors.ts";
import { defineOp, type RunContext } from "../ops/define.ts";
import { blocked, counted, Deletion, dryRun } from "../ops/deletion.ts";
import { actorRef, owner, projectRef, recordId, stamp } from "../ops/fields.ts";
import {
  checkEditable,
  entryActor,
  humanActor,
  rates,
  settings,
  subject,
  timeOwner,
} from "./access.ts";
import { checkProjectBudgets } from "./budgets.ts";
import {
  dayAt,
  iso,
  midnight,
  monday,
  plusDays,
  range,
  timeBound,
  timezone,
} from "./calendar.ts";
import { protectTime } from "./deletion.ts";
import { calculations, getEntry, queryEntries } from "./entries.ts";
import { assertMonday, findWeek, weekDate } from "./grid.ts";
import { clientRef } from "./master.ts";
import { projectById } from "./mutations.ts";

const personWeek = { actor: actorRef, week: weekDate };
async function weekRows(ctx: RunContext, actorId: string, week: string) {
  assertMonday(week);
  const zone = timezone(ctx);
  return queryEntries(ctx, {
    actorIds: [actorId],
    start: midnight(week, zone),
    end: midnight(plusDays(week, 7), zone),
  });
}
async function clearWeekCards(ctx: RunContext, weekId: string, action: string) {
  const items = await ctx.db
    .select()
    .from(s.inboxItem)
    .where(
      and(eq(s.inboxItem.timeWeekId, weekId), isNull(s.inboxItem.clearedAt)),
    );
  for (const item of items)
    await ctx.audit.update("inbox_item", item, {
      clearedAt: stamp(ctx),
      action,
    });
}
const submit = defineOp({
  name: "time.submit",
  kind: "write",
  summary: "Submit your timesheet week for approval.",
  positional: ["week"],
  input: z.strictObject({ week: weekDate }),
  async handler(ctx, { week }) {
    assertMonday(week);
    const person = await humanActor(ctx);
    const old = await findWeek(ctx, person.id, week);
    if (old?.state === "submitted") return old;
    if (old?.state === "approved")
      conflict("This week is approved. Ask the owner to reopen it.");
    if (week > monday(dayAt(ctx.now, timezone(ctx))))
      validation("Choose the current week or an earlier week.");
    const entries = await weekRows(ctx, person.id, week);
    if (entries.some(({ entry }) => !entry.endedAt))
      conflict("Stop the week's running timer before submitting.");
    const config = await settings(ctx);
    const loose = entries.filter(({ entry }) => !entry.projectId);
    if (config.requireProject && loose.length)
      validation(
        `Give ${loose.length === 1 ? "one entry" : `${loose.length} entries`} a project before submitting the week.`,
        "Use time.bulk_update with the entry IDs and a project slug, then submit again.",
      );
    const values = {
      state: "submitted" as const,
      submittedAt: stamp(ctx),
      decidedAt: null,
      decidedBy: null,
      note: null,
    };
    const saved = old
      ? await ctx.audit.update("time_week", old, values)
      : await ctx.audit.insert("time_week", {
          ...values,
          actorId: person.id,
          week,
        });
    await clearWeekCards(ctx, saved.id, "submitted");
    const owners = await ctx.db
      .select({ id: s.actor.id })
      .from(s.actor)
      .where(
        and(
          eq(s.actor.role, "owner"),
          eq(s.actor.kind, "human"),
          isNull(s.actor.disabledAt),
        ),
      );
    for (const owner of owners)
      await ctx.audit.insert("inbox_item", {
        kind: "time_submitted",
        actorId: owner.id,
        timeWeekId: saved.id,
        title: `Woche von ${person.name} freigeben`,
      });
    return saved;
  },
});
async function decide(
  ctx: RunContext,
  actor: string,
  week: string,
  state: "approved" | "rejected" | "open",
  note?: string,
) {
  await timeOwner(ctx);
  assertMonday(week);
  const person = await subject(ctx, actor, true, true);
  const old = await findWeek(ctx, person.id, week);
  if (!old) conflict("Submit this week before deciding it.");
  if (state !== "open" && old.state !== "submitted")
    conflict("Choose a submitted week.");
  if (old.state === state) return old;
  if (
    state === "approved" &&
    (await weekRows(ctx, person.id, week)).some(({ entry }) => !entry.endedAt)
  )
    conflict("Stop the week's running timer before approving.");
  const saved = await ctx.audit.update("time_week", old, {
    state,
    note: note ?? null,
    submittedAt: state === "open" ? null : old.submittedAt,
    decidedBy: state === "open" ? null : ctx.actor.id,
    decidedAt: state === "open" ? null : stamp(ctx),
  });
  await clearWeekCards(ctx, old.id, state);
  if (state === "rejected")
    await ctx.audit.insert("inbox_item", {
      kind: "time_rejected",
      actorId: person.id,
      timeWeekId: saved.id,
      title: `Woche vom ${week} abgelehnt`,
    });
  return saved;
}
const approve = defineOp({
  name: "time.approve",
  kind: "write",
  summary: "Approve and freeze a submitted week.",
  positional: ["actor", "week"],
  input: z.strictObject(personWeek),
  handler: (ctx, { actor, week }) => decide(ctx, actor, week, "approved"),
});
const reject = defineOp({
  name: "time.reject",
  kind: "write",
  summary: "Reject a submitted week with a note.",
  positional: ["actor", "week"],
  input: z.strictObject({
    ...personWeek,
    note: z.string().trim().min(1).max(600).describe("Reason for rejection."),
  }),
  handler: (ctx, { actor, week, note }) =>
    decide(ctx, actor, week, "rejected", note),
});
const reopen = defineOp({
  name: "time.reopen",
  kind: "write",
  summary: "Reopen a timesheet week.",
  positional: ["actor", "week"],
  input: z.strictObject(personWeek),
  handler: (ctx, { actor, week }) => decide(ctx, actor, week, "open"),
});

export const periodFields = { from: timeBound, to: timeBound };
export function period(ctx: RunContext, from: string, to: string) {
  const bounds = range(timezone(ctx), from, to);
  return { start: Number(bounds.start), end: Number(bounds.end) };
}
const invoiceRef = z
  .string()
  .trim()
  .min(1)
  .max(120)
  .describe("Invoice reference.");
const ids = z
  .array(recordId)
  .min(1)
  .max(500)
  .optional()
  .describe("Explicit time entry UUIDs.");
const invoice = defineOp({
  name: "time.invoice",
  kind: "write",
  summary: "Mark finished billable entries as invoiced.",
  positional: ["ref"],
  input: z.strictObject({
    ref: invoiceRef,
    ids,
    from: timeBound.optional(),
    to: timeBound.optional(),
    client: clientRef.optional(),
    project: projectRef.optional(),
  }),
  async handler(ctx, { ref, ids, from, to, client, project }) {
    await timeOwner(ctx);
    if (ids ? from || to || client || project : !from || !to)
      validation(
        "Pass entry IDs or a from and to range with optional client or project.",
      );
    const bounds = from && to ? period(ctx, from, to) : undefined;
    if (ids) for (const id of new Set(ids)) await getEntry(ctx, id);
    const config = await settings(ctx);
    const rows = await queryEntries(
      ctx,
      ids
        ? { entryIds: ids }
        : {
            ...bounds,
            clients: client ? [client] : undefined,
            projects: project ? [project] : undefined,
            billable: true,
            invoiced: false,
            onlyFinished: true,
          },
    );
    const changed = [];
    for (const row of rows) {
      const { entry } = row;
      if (!entry.endedAt || !entry.billable || entry.invoiceRef) {
        if (entry.invoiceRef === ref) continue;
        conflict("Choose finished, billable, uninvoiced entries.");
      }
      if (
        bounds &&
        (Date.parse(entry.startedAt) < bounds.start ||
          Date.parse(entry.endedAt) > bounds.end)
      )
        conflict(
          "The range cuts through an entry. Split the entry or expand the range before invoicing.",
        );
      const totals = calculations(ctx, config, row);
      await ctx.audit.update("time_entry", entry, {
        invoiceBilledSeconds: totals.roundedSeconds,
        invoiceAmountCents: totals.amountCents,
        invoiceRoundingMinutes:
          row.client?.roundingMinutes ?? config.roundingMinutes,
        invoiceRoundingMode: config.roundingMode,
        invoiceRef: ref,
        invoicedAt: stamp(ctx),
      });
      changed.push(entry.id);
    }
    return { ref, ids: changed, count: changed.length };
  },
});
const uninvoice = defineOp({
  name: "time.uninvoice",
  kind: "destructive",
  summary: "Remove an invoice reference from recorded time.",
  positional: ["ref"],
  input: z.strictObject({ ref: invoiceRef.optional(), ids }),
  async handler(ctx, { ref, ids }) {
    await timeOwner(ctx);
    if (Boolean(ref) === Boolean(ids))
      validation("Pass an invoice reference or entry IDs.");
    const entries = ids
      ? await Promise.all([...new Set(ids)].map((id) => getEntry(ctx, id)))
      : await ctx.db
          .select()
          .from(s.timeEntry)
          .where(eq(s.timeEntry.invoiceRef, ref as string));
    const changed = [];
    for (const entry of entries) {
      if (!entry.invoicedAt) continue;
      await ctx.audit.update("time_entry", entry, {
        invoiceRef: null,
        invoicedAt: null,
        invoiceBilledSeconds: null,
        invoiceAmountCents: null,
        invoiceRoundingMinutes: null,
        invoiceRoundingMode: null,
      });
      changed.push(entry.id);
    }
    return { ref: ref ?? null, ids: changed, count: changed.length };
  },
});
const invoices = defineOp({
  name: "time.invoices",
  kind: "read",
  summary: "List complete frozen totals by invoice reference.",
  input: z.strictObject({}),
  async handler(ctx) {
    await timeOwner(ctx);
    const latest = max(s.timeEntry.invoicedAt);
    const rows = await ctx.db
      .select({
        ref: s.timeEntry.invoiceRef,
        invoicedAt: latest,
        amount: sum(s.timeEntry.invoiceAmountCents),
      })
      .from(s.timeEntry)
      .where(isNotNull(s.timeEntry.invoiceRef))
      .groupBy(s.timeEntry.invoiceRef)
      .orderBy(desc(latest), s.timeEntry.invoiceRef);
    return rows.flatMap(({ ref, invoicedAt, amount }) =>
      ref && invoicedAt
        ? [{ ref, invoicedAt: iso(invoicedAt), amountCents: Number(amount) }]
        : [],
    );
  },
});
const rerate = defineOp({
  name: "time.rerate",
  kind: "write",
  summary: "Apply current rates to completed uninvoiced entries.",
  input: z.strictObject({
    ...periodFields,
    project: projectRef.optional(),
    actor: actorRef.optional(),
  }),
  async handler(ctx, { from, to, project, actor }) {
    await timeOwner(ctx);
    const config = await settings(ctx);
    const rows = await queryEntries(ctx, {
      ...period(ctx, from, to),
      projects: project ? [project] : undefined,
      actors: actor ? [actor] : undefined,
      invoiced: false,
      onlyFinished: true,
    });
    const ids: string[] = [];
    for (const { entry } of rows) {
      const current = rates(
        config,
        await entryActor(ctx, entry.actorId),
        await projectById(ctx, entry.projectId),
      );
      if (
        entry.rateCents === current.rateCents &&
        entry.costRateCents === current.costRateCents
      )
        continue;
      await checkEditable(ctx, entry, config);
      await ctx.audit.update("time_entry", entry, {
        ...current,
        updatedAt: stamp(ctx),
      });
      ids.push(entry.id);
    }
    const affectedProjects = [
      ...new Set(
        rows
          .filter(({ entry }) => ids.includes(entry.id) && entry.projectId)
          .map(({ entry }) => entry.projectId as string),
      ),
    ];
    if (affectedProjects.length) {
      await checkProjectBudgets(ctx, affectedProjects);
    }
    return { ids, count: ids.length };
  },
});
const deleteWeek = defineOp({
  name: "time.week_delete",
  kind: "destructive",
  summary:
    "Owner only. Delete open or rejected timesheet metadata and retain recorded hours. Preview with dryRun.",
  positional: ["actor", "week"],
  input: z.strictObject({ ...personWeek, dryRun }),
  async handler(ctx, { actor, week, dryRun }) {
    owner(ctx);
    const person = await subject(ctx, actor, true, true);
    const row = found(await findWeek(ctx, person.id, week), "Timesheet week");
    if (row.state === "submitted" || row.state === "approved")
      blocked(
        "Reopen the week before deleting its metadata.",
        [counted("timesheet weeks", [`${actor}: ${week}`])],
        [{ op: "time.reopen", input: { actor, week } }],
      );
    const entries = await ctx.db.query.timeEntry.findMany({
      where: eq(s.timeEntry.weekId, row.id),
    });
    await protectTime(ctx, entries);
    const plan = new Deletion(ctx, row.id, dryRun);
    plan.add(
      "moved",
      "time entries detached from week",
      entries.map(({ id }) => id),
      async () => {
        for (const entry of entries)
          await ctx.audit.update("time_entry", entry, { weekId: null });
      },
    );
    plan.remove(
      "inbox_item",
      await ctx.db.query.inboxItem.findMany({
        where: eq(s.inboxItem.timeWeekId, row.id),
      }),
    );
    plan.remove("time_week", [row], ({ week }) => week);
    return plan.finish(`Deleted timesheet metadata for @${actor}, ${week}.`, {
      entity: "time_week",
      id: row.id,
    });
  },
});
export const workflowOps = [
  submit,
  approve,
  reject,
  reopen,
  deleteWeek,
  invoice,
  uninvoice,
  invoices,
  rerate,
] as const;
