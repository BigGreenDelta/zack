import { createHash } from "node:crypto";
import { and, eq, inArray, sql } from "drizzle-orm";
import { z } from "zod";
import * as s from "../db/schema.ts";
import { conflict, validation } from "../errors.ts";
import { Audit } from "../events.ts";
import { defineOp, type RunContext } from "../ops/define.ts";
import {
  actorRef,
  datetime,
  getActor,
  getProject,
  projectRef,
  recordId,
  stamp,
} from "../ops/fields.ts";
import { availableHandle } from "../ops/people.ts";
import {
  checkTimeSnapshot,
  frozenReason,
  linkedWeek,
  rates,
  settings,
  timeOwner,
} from "./access.ts";
import { iso } from "./calendar.ts";
import { cents, clientRef, getClient } from "./master.ts";
import { activeEntry } from "./mutations.ts";

const upstream = z
  .string()
  .regex(/^[A-Za-z0-9_-]{1,120}$/)
  .describe("Clockify record ID.");
const name = z.string().trim().min(1).max(120);
const rate = z.strictObject({
  amount: cents.describe("Hourly rate in cents."),
  currency: z
    .string()
    .regex(/^[A-Z]{3}$/)
    .describe("Rate currency."),
});
const schema = z.strictObject({
  dryRun: z
    .boolean()
    .optional()
    .describe("Preview the batch without committing changes."),
  clients: z
    .array(
      z.strictObject({
        id: upstream,
        name: name.describe("Client name."),
        address: z
          .string()
          .max(8000)
          .nullable()
          .optional()
          .describe("Client address."),
        note: z
          .string()
          .max(8000)
          .nullable()
          .optional()
          .describe("Client note."),
        archived: z.boolean().optional().describe("Archived in Clockify."),
      }),
    )
    .max(5000)
    .optional()
    .describe("Clockify clients needed by the batch."),
  projects: z
    .array(
      z.strictObject({
        id: upstream,
        name: name.describe("Project name."),
        clientId: upstream.nullable().optional(),
        color: z
          .string()
          .max(32)
          .nullable()
          .optional()
          .describe("Project color."),
        note: z
          .string()
          .max(8000)
          .nullable()
          .optional()
          .describe("Project note."),
        billable: z.boolean().describe("Default billable status."),
        rate: rate.nullable().optional().describe("Project hourly rate."),
        archived: z.boolean().optional().describe("Archived in Clockify."),
      }),
    )
    .max(5000)
    .optional()
    .describe("Clockify projects needed by the batch."),
  people: z
    .array(
      z.strictObject({
        id: upstream,
        name: name.describe("Person name."),
        email: z.email().max(320).describe("Sign-in email."),
      }),
    )
    .max(5000)
    .optional()
    .describe("Clockify users needed by the batch."),
  entries: z
    .array(
      z.strictObject({
        id: upstream,
        actorId: upstream,
        projectId: upstream.nullable(),
        description: z.string().max(8000).describe("Recorded description."),
        start: datetime,
        end: datetime.nullable(),
        billable: z.boolean().describe("Billable in Clockify."),
        tags: z
          .array(z.string().max(200))
          .max(100)
          .describe("Clockify tag, task and type labels."),
        rate: rate.nullable().optional().describe("Hourly billing rate."),
        cost: rate.nullable().optional().describe("Hourly cost rate."),
      }),
    )
    .max(250)
    .optional()
    .describe("Up to 250 normalized time entries."),
  map: z
    .strictObject({
      clients: z
        .record(upstream, clientRef)
        .optional()
        .describe("Clockify client ID to Zack client."),
      projects: z
        .record(upstream, projectRef)
        .optional()
        .describe("Clockify project ID to Zack project slug."),
      people: z
        .record(upstream, actorRef)
        .optional()
        .describe("Clockify user ID to Zack person handle."),
    })
    .optional()
    .describe("Explicit mappings to existing Zack records."),
});
const external = (id: string) => `clockify:${id}`;
type Match = {
  clockifyId: string;
  clockifyName: string;
  target: string;
  action: "create" | "match";
};
class PreviewResult extends Error {
  constructor(readonly result: Awaited<ReturnType<typeof applyBatch>>) {
    super("Clockify preview");
  }
}

async function applyBatch(ctx: RunContext, input: z.output<typeof schema>) {
  const config = await settings(ctx);
  const conflicts: { clockifyId: string; reason: string }[] = [];
  const clients = new Map<string, typeof s.client.$inferSelect>();
  const projects = new Map<string, typeof s.project.$inferSelect>();
  const people = new Map<string, typeof s.actor.$inferSelect>();
  const plan = {
    clients: [] as Match[],
    projects: [] as Match[],
    people: [] as Match[],
  };
  const counts = {
    created: 0,
    updated: 0,
    unchanged: 0,
    staleRunning: 0,
    runningConflict: 0,
    frozenConflict: 0,
  };
  const money = (
    value: { amount: number; currency: string } | null | undefined,
  ) => {
    if (value?.amount && value.currency !== config.currency)
      validation(
        "Set the matching workspace currency before importing nonzero Clockify rates.",
      );
    return value?.amount;
  };
  for (const row of input.clients ?? []) {
    const mapped = input.map?.clients?.[row.id];
    const [existing] = mapped
      ? [await getClient(ctx, mapped)]
      : await ctx.db
          .select()
          .from(s.client)
          .where(
            sql`${s.client.externalRef} = ${external(row.id)} or lower(${s.client.name}) = lower(${row.name})`,
          )
          .orderBy(
            sql`(${s.client.externalRef} = ${external(row.id)}) desc nulls last`,
          )
          .limit(1);
    const client =
      existing ??
      (await ctx.audit.insert("client", {
        name: row.name,
        address: row.address,
        note: row.note,
        externalRef: external(row.id),
        archivedAt: row.archived ? stamp(ctx) : null,
      }));
    clients.set(row.id, client);
    plan.clients.push({
      clockifyId: row.id,
      clockifyName: row.name,
      target: client.name,
      action: existing ? "match" : "create",
    });
  }
  for (const row of input.projects ?? []) {
    const mapped = input.map?.projects?.[row.id];
    const [match, ...ambiguous] = mapped
      ? [await getProject(ctx, mapped)]
      : await ctx.db
          .select()
          .from(s.project)
          .where(
            sql`${s.project.externalRef} = ${external(row.id)} or lower(${s.project.name}) = lower(${row.name})`,
          )
          .orderBy(
            sql`(${s.project.externalRef} = ${external(row.id)}) desc nulls last, ${s.project.slug}`,
          )
          .limit(2);
    if (!mapped && ambiguous.length && match.externalRef !== external(row.id))
      conflict(
        "More than one project matches by name. Add an explicit project mapping.",
      );
    const clientId = row.clientId
      ? (clients.get(row.clientId)?.id ??
        (
          await ctx.db.query.client.findFirst({
            where: eq(s.client.externalRef, external(row.clientId)),
          })
        )?.id ??
        null)
      : null;
    if (row.clientId && !clientId)
      validation("Include the Clockify client's record in the batch.");
    const project = match
      ? !match.externalRef || (!match.clientId && clientId)
        ? await ctx.audit.update("project", match, {
            externalRef: match.externalRef ?? external(row.id),
            clientId: match.clientId ?? clientId,
          })
        : match
      : await ctx.audit.insert("project", {
          name: row.name,
          slug: await availableHandle(
            row.name,
            async (slug) =>
              !!(await ctx.db.query.project.findFirst({
                where: eq(s.project.slug, slug),
              })),
          ),
          tier: clientId ? "beratung" : "firma",
          clientId,
          color: row.color,
          note: row.note,
          archivedAt: row.archived ? stamp(ctx) : null,
          externalRef: external(row.id),
          billable: row.billable,
          hourlyRateCents: money(row.rate),
        });
    projects.set(row.id, project);
    plan.projects.push({
      clockifyId: row.id,
      clockifyName: row.name,
      target: project.slug,
      action: match ? "match" : "create",
    });
  }
  for (const row of input.people ?? []) {
    const email = row.email.toLowerCase();
    const mapped = input.map?.people?.[row.id];
    const [{ person: existing } = { person: undefined }] = mapped
      ? [{ person: await getActor(ctx, mapped, false) }]
      : await ctx.db
          .select({ person: s.actor })
          .from(s.actor)
          .leftJoin(s.user, eq(s.actor.userId, s.user.id))
          .where(
            and(
              eq(s.actor.kind, "human"),
              sql`lower(coalesce(${s.user.email}, ${s.actor.inviteEmail})) = ${email}`,
            ),
          )
          .orderBy(sql`${s.actor.userId} is null`)
          .limit(1);
    if (existing && existing.kind !== "human")
      validation("Map Clockify users to human actors.");
    const person =
      existing ??
      (await ctx.audit.insert("actor", {
        kind: "human",
        role: "member",
        handle: await availableHandle(
          email.split("@")[0],
          async (handle) =>
            !!(await ctx.db.query.actor.findFirst({
              where: eq(s.actor.handle, handle),
            })),
        ),
        name: row.name,
        inviteEmail: email,
      }));
    people.set(row.id, person);
    plan.people.push({
      clockifyId: row.id,
      clockifyName: row.name,
      target: person.handle,
      action: existing ? "match" : "create",
    });
  }

  // Close imported timers first, so a newer running entry can follow in the same batch.
  const sorted = [...(input.entries ?? [])].sort(
    (a, b) =>
      Number(!a.end) - Number(!b.end) ||
      Date.parse(b.start) - Date.parse(a.start),
  );
  for (const row of sorted) {
    const person = people.get(row.actorId);
    if (!person) validation("Include the Clockify user's record in the batch.");
    const project = row.projectId
      ? (projects.get(row.projectId) ??
        (await ctx.db.query.project.findFirst({
          where: eq(s.project.externalRef, external(row.projectId)),
        })))
      : null;
    if (row.projectId && !project)
      validation("Include the Clockify project's record in the batch.");
    const startedAt = iso(row.start);
    const endedAt = row.end ? iso(row.end) : null;
    if (endedAt && Date.parse(endedAt) <= Date.parse(startedAt))
      validation("Fix Clockify entries whose end is at or before their start.");
    if (!endedAt && ctx.now.getTime() - Date.parse(startedAt) >= 86400000) {
      counts.staleRunning++;
      continue;
    }
    const externalRef = external(row.id);
    const prior = await ctx.db.query.timeEntry.findFirst({
      where: eq(s.timeEntry.externalRef, externalRef),
    });
    const tags = [...new Set(row.tags)].sort();
    const fingerprint = createHash("sha256")
      .update(
        JSON.stringify([
          person.id,
          project?.id,
          startedAt,
          endedAt,
          row.billable,
          row.description,
          tags,
          row.rate ?? null,
          row.cost ?? null,
        ]),
      )
      .digest("hex");
    if (prior?.importFingerprint === fingerprint) {
      counts.unchanged++;
      continue;
    }
    const locked =
      (prior && (await frozenReason(ctx, prior, config))) ??
      (await frozenReason(
        ctx,
        {
          actorId: person.id,
          startedAt,
          endedAt,
          invoiceRef: null,
        },
        config,
      ));
    if (locked) {
      counts.frozenConflict++;
      conflicts.push({ clockifyId: row.id, reason: locked });
      continue;
    }
    if (!endedAt) {
      const current = await activeEntry(ctx, person.id);
      if ((current && current.id !== prior?.id) || prior?.invoicedAt) {
        counts.runningConflict++;
        continue;
      }
    }
    const currentRates = rates(config, person, project ?? null);
    const samePlacement =
      prior &&
      prior.actorId === person.id &&
      prior.projectId === (project?.id ?? null);
    const importRateCents = money(row.rate) ?? null;
    const importCostRateCents = money(row.cost) ?? null;
    const values = {
      actorId: person.id,
      projectId: project?.id ?? null,
      description: row.description,
      billable: row.billable,
      startedAt,
      endedAt,
      tags,
      externalRef,
      importFingerprint: fingerprint,
      importRateCents,
      importCostRateCents,
      rateCents:
        importRateCents ??
        (samePlacement && prior.importRateCents === null
          ? prior.rateCents
          : currentRates.rateCents),
      costRateCents:
        importCostRateCents ??
        (samePlacement && prior.importCostRateCents === null
          ? prior.costRateCents
          : currentRates.costRateCents),
      source: "import" as const,
      updatedAt: stamp(ctx),
      weekId: await linkedWeek(ctx, person.id, startedAt),
    };
    if (prior) {
      await ctx.audit.update("time_entry", prior, values);
      counts.updated++;
    } else {
      await ctx.audit.insert("time_entry", {
        ...values,
        createdBy: ctx.actor.id,
      });
      counts.created++;
    }
  }
  return { plan, counts, conflicts };
}

const clockifyImport = defineOp({
  name: "time.import",
  kind: "write",
  summary: "Plan or apply a normalized Clockify import batch.",
  input: schema,
  async handler(ctx, input) {
    await timeOwner(ctx);
    if (input.dryRun) {
      try {
        await ctx.db.transaction(async (db) => {
          const audit = new Audit(db, {
            actorId: ctx.actor.id,
            via: ctx.via,
            at: stamp(ctx),
            op: "time.import",
          });
          throw new PreviewResult(
            await applyBatch({ ...ctx, db, audit }, input),
          );
        });
      } catch (error) {
        if (error instanceof PreviewResult)
          return { dryRun: true, ...error.result, eventId: null };
        throw error;
      }
      throw new Error("Missing Clockify preview result.");
    }
    const result = await applyBatch(ctx, input);
    const event = await ctx.audit.flush("Imported a Clockify batch.");
    return { dryRun: false, ...result, eventId: event?.id ?? null };
  },
});
const revertImport = defineOp({
  name: "time.import_revert",
  kind: "destructive",
  summary: "Undo a Clockify import's batches in one transaction.",
  input: z.strictObject({
    events: z
      .array(recordId)
      .min(1)
      .max(250)
      .describe("Import event UUIDs in the order the CLI returned them."),
  }),
  async handler(ctx, { events }) {
    await timeOwner(ctx);
    const ids = [...new Set(events)];
    const records = await ctx.db
      .select()
      .from(s.event)
      .where(and(eq(s.event.op, "time.import"), inArray(s.event.id, ids)));
    if (records.length !== ids.length)
      validation("Pass only Clockify import event IDs.");
    const reverted = await ctx.db
      .select()
      .from(s.event)
      .where(inArray(s.event.revertsId, ids));
    if (reverted.length)
      conflict("One or more import batches have already been reverted.");
    const byId = new Map(records.map((record) => [record.id, record]));
    const config = await settings(ctx);
    for (const id of ids.reverse()) {
      const record = byId.get(id);
      if (!record) validation("Pass only Clockify import event IDs.");
      for (const change of [...record.changes].reverse()) {
        if (change.entity === "time_entry") {
          await checkTimeSnapshot(ctx, change.before, config);
          await checkTimeSnapshot(ctx, change.after, config);
        }
        await ctx.audit.reverse(change, ctx.actor.kind);
      }
      await ctx.audit.flush("Reverted a Clockify import batch.", id, {
        entity: record.entity,
        id: record.entityId,
      });
    }
    return { count: records.length };
  },
});
export const importOps = [clockifyImport, revertImport] as const;
