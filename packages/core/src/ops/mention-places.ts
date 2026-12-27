import { randomUUID } from "node:crypto";
import {
  and,
  desc,
  eq,
  isNull,
  notInArray,
  or,
  type SQLWrapper,
  sql,
} from "drizzle-orm";
import { asServer } from "../acl/identity.ts";
import { levelsOf } from "../acl/levels.ts";
import { mayEdit } from "../acl/recipients.ts";
import { readAreas } from "../areas.ts";
import * as s from "../db/schema.ts";
import { agentRules, textDraft } from "../db/schema-ours.ts";
import { fieldLimits } from "../text-limits.ts";
import type { RunContext } from "./define.ts";
import { docPlaybookSchema } from "./memory-core.ts";
import { updateDoc } from "./projects.ts";

export type Place = {
  kind:
    | "client"
    | "project"
    | "doc"
    | "task"
    | "idea"
    | "contact"
    | "asset"
    | "routine"
    | "rules"
    | "playbook"
    | "comment"
    | "ideaComment";
  id: string;
  fields: s.Snapshot;
  draft?: string;
  blockerKey?: string;
  allowed: boolean;
  comment?: { parent: string; otherAuthor: boolean };
  fits?: (values: s.Snapshot) => boolean;
  save: ((values: s.Snapshot) => Promise<unknown>) | null;
};

const limits = (caps: Record<string, number>) => (values: s.Snapshot) =>
  Object.entries(caps).every(
    ([key, cap]) => String(values[key] ?? "").length <= cap,
  );

/** Include inaccessible texts in the totals. Their identifiers and words
 * never go into the answer. All writes run under the ordinary caller role. */
export async function mentionPlaces(ctx: RunContext, names: string[]) {
  const { db } = ctx;
  const areas = await readAreas(db);
  const at = ctx.now.toISOString();
  const patterns = `{${names.map((name) => `%@${name}%`).join(",")}}`;
  const contains = (...fields: SQLWrapper[]) =>
    or(
      ...fields.map(
        (field) => sql`${field}::text ilike any (${patterns}::text[])`,
      ),
    );
  return asServer(db, async () => {
    const places: Place[] = [];
    const t = s.task;
    const blockers = new Map<string, Place>();
    // task.unblock checks the latest blocker comment, even if an older
    // one has the same words. Include its ID in the undo key.
    const latest = db
      .select({ id: s.comment.id })
      .from(s.comment)
      .where(and(eq(s.comment.taskId, t.id), eq(s.comment.kind, "blocker")))
      .orderBy(desc(s.comment.createdAt))
      .limit(1);
    // Picking an option posts a new comment. Keep the original words for
    // dispatch and answer cursors, but reserve mentions while it can be picked.
    for (const { id, options } of await db
      .select({ id: t.id, options: t.options })
      .from(t)
      .where(and(notInArray(t.status, ["done", "trash"]), contains(t.options))))
      places.push({
        kind: "task",
        id,
        fields: { options },
        allowed: true,
        save: null,
      });
    const taskFields = {
      title: t.title,
      body: t.body,
      blocker: t.blocker,
    };
    for (const {
      id,
      commentId,
      fields: { blocker, ...fields },
    } of await db
      .select({
        id: t.id,
        fields: taskFields,
        commentId: sql<
          string | null
        >`case when ${t.blocker} is not null then ${latest} end`,
      })
      .from(t)
      .where(contains(...Object.values(taskFields)))) {
      const task: Place = {
        kind: "task",
        id,
        allowed: true,
        fields,
        save: (values) =>
          db
            .update(t)
            .set({ ...values, updatedAt: at })
            .where(eq(t.id, id)),
      };
      places.push(task);
      if (blocker) {
        const place = {
          ...task,
          fields: { blocker },
          blockerKey: `blocker:${id}`,
        };
        if (commentId) blockers.set(commentId, place);
        places.push(place);
      }
    }
    for (const idea of [false, true]) {
      const c = idea ? s.ideaComment : s.comment;
      const rows = await db
        .select({
          row: c,
          ownerId: s.actor.ownerId,
        })
        .from(c)
        .leftJoin(
          s.actor,
          and(eq(s.actor.id, c.authorId), eq(s.actor.kind, "agent")),
        )
        .where(contains(c.body));
      for (const { row, ownerId } of rows) {
        const comment = {
          kind: idea ? "ideaComment" : "comment",
          id: row.id,
          allowed: !idea || areas.ideas,
          comment: {
            parent: "taskId" in row ? row.taskId : row.ideaId,
            otherAuthor:
              ctx.actor.role !== "owner" &&
              row.authorId !== ctx.actor.id &&
              ownerId !== ctx.actor.id,
          },
          fields: { body: row.body },
          // Rename in place without marking the author's comment edited.
          save: (values) => db.update(c).set(values).where(eq(c.id, row.id)),
        } satisfies Place;
        const current = idea ? undefined : blockers.get(row.id);
        if (current?.save && current.fields.blocker === row.body) {
          current.blockerKey += `:${row.id}`;
          current.comment = comment.comment;
          current.fields.body = row.body;
          const saveTask = current.save;
          current.save = async ({ blocker, body }) => {
            await saveTask({ blocker });
            await comment.save({ body });
          };
        } else {
          places.push(comment);
        }
      }
    }
    const d = s.doc;
    for (const row of await db
      .select()
      .from(d)
      .where(contains(d.title, d.bodyMd, d.standMd, d.agentNotes, d.playbook)))
      places.push({
        kind: "doc",
        id: row.id,
        allowed: areas.wiki,
        fields: {
          title: row.title,
          bodyMd: row.bodyMd,
          standMd: row.standMd,
          agentNotes: row.agentNotes,
          playbook: row.playbook,
        },
        fits: (values) =>
          !values.playbook ||
          docPlaybookSchema.safeParse(values.playbook).success,
        // Use the ordinary page writer and version. Only the batch records history.
        save: (values) =>
          updateDoc(
            { ...ctx, audit: ctx.audit.sibling() },
            row,
            values,
            undefined,
            row.updatedAt,
            true, // A rename does not review or revive the page.
          ),
      });
    const p = s.playbook;
    const template = {
      name: p.name,
      whenToUse: p.whenToUse,
      hypothesisTemplate: p.hypothesisTemplate,
      metric: p.metric,
      defaultThreshold: p.defaultThreshold,
      durationLabel: p.durationLabel,
      steps: p.steps,
      notice: p.notice,
    };
    for (const { id, fields } of await db
      .select({ id: p.id, fields: template })
      .from(p)
      .where(contains(...Object.values(template)))) {
      places.push({
        kind: "playbook",
        id,
        fields,
        allowed: areas.ideas,
        fits: limits({
          name: 120,
          whenToUse: 600,
          hypothesisTemplate: 600,
          metric: 300,
          defaultThreshold: 300,
          durationLabel: 60,
          notice: 1200,
        }),
        save: (values) =>
          db
            .update(p)
            .set({ ...values, updatedAt: at })
            .where(eq(p.id, id)),
      });
    }
    const r = s.routine;
    for (const row of await db
      .select({ id: r.id, title: r.title, body: r.body })
      .from(r)
      .where(and(isNull(r.removedAt), contains(r.title, r.body))))
      places.push({
        kind: "routine",
        id: row.id,
        allowed: true,
        fields: { title: row.title, body: row.body },
        save: (values) => db.update(r).set(values).where(eq(r.id, row.id)),
      });
    for (const row of await db
      .select()
      .from(agentRules)
      .where(contains(agentRules.text)))
      places.push({
        kind: "rules",
        id: row.id,
        allowed: ctx.actor.role === "owner",
        fields: { text: row.text },
        fits: limits({ text: fieldLimits.agentRules }),
        save: (values) =>
          db.update(agentRules).set(values).where(eq(agentRules.id, row.id)),
      });
    for (const row of await db
      .select({ id: s.idea.id, notesMd: s.idea.notesMd })
      .from(s.idea)
      .where(contains(s.idea.notesMd)))
      places.push({
        kind: "idea",
        id: row.id,
        allowed: areas.ideas,
        fields: { notesMd: row.notesMd },
        save: (values) =>
          db
            .update(s.idea)
            .set({ ...values, updatedAt: at })
            .where(eq(s.idea.id, row.id)),
      });
    for (const row of await db
      .select({
        id: s.asset.id,
        notes: s.asset.notes,
        archivedAt: s.asset.archivedAt,
      })
      .from(s.asset)
      .where(contains(s.asset.notes)))
      places.push({
        kind: "asset",
        id: row.id,
        allowed: areas.asse && !row.archivedAt,
        fields: { notes: row.notes },
        fits: limits({ notes: fieldLimits.assetNotes }),
        save: (values) =>
          db.update(s.asset).set(values).where(eq(s.asset.id, row.id)),
      });
    const c = s.crmContact;
    for (const { row, archived } of await db
      .select({
        row: { id: c.id, notes: c.notes },
        archived: s.project.archivedAt,
      })
      .from(c)
      .innerJoin(s.project, eq(c.projectId, s.project.id))
      .where(contains(c.notes)))
      places.push({
        kind: "contact",
        id: row.id,
        allowed: !archived,
        fields: { notes: row.notes },
        fits: limits({ notes: fieldLimits.crmText }),
        save: (values) =>
          db
            .update(c)
            .set({ ...values, updatedAt: ctx.now })
            .where(eq(c.id, row.id)),
      });
    const level = await levelsOf(db, ctx.actor);
    for (const kind of ["project", "client"] as const) {
      const table = kind === "project" ? s.project : s.client;
      for (const { id, note } of await db
        .select({ id: table.id, note: table.note })
        .from(table)
        .where(contains(table.note)))
        places.push({
          kind,
          id,
          fields: { note },
          allowed:
            kind === "project"
              ? level(id) === "admin"
              : areas.time && ctx.actor.role === "owner",
          fits: limits({ note: 2000 }),
          save: (values) =>
            db.update(table).set(values).where(eq(table.id, id)),
        });
    }
    const draft = textDraft;
    const drafts = await db
      .select({
        row: draft,
        removed: r.removedAt,
        archived: s.asset.archivedAt,
        projectArchived: s.project.archivedAt,
      })
      .from(draft)
      .leftJoin(r, eq(r.id, draft.routineId))
      .leftJoin(s.asset, eq(s.asset.id, draft.assetId))
      .leftJoin(c, eq(c.id, draft.contactId))
      .leftJoin(s.project, eq(s.project.id, c.projectId))
      .where(contains(draft.text, draft.base));
    for (const { row, removed, archived, projectArchived } of drafts) {
      const kind = row.kind === "page" ? "doc" : row.kind;
      const id = row[`${kind}Id`];
      if (!id) continue;
      const allowed = {
        rules: ctx.actor.role === "owner",
        doc: areas.wiki,
        idea: areas.ideas,
        asset: areas.asse && !archived,
        routine: !removed,
        task: true,
        contact: !projectArchived,
      }[kind];
      places.push({
        kind,
        id,
        draft: row.id,
        allowed,
        fields: { text: row.text, base: row.base },
        fits: limits({
          text:
            kind === "rules"
              ? fieldLimits.agentRules
              : kind === "asset"
                ? fieldLimits.assetNotes
                : kind === "contact"
                  ? fieldLimits.crmText
                  : Infinity,
        }),
        save: async (values) => {
          await db
            .update(draft)
            .set({ ...values, revision: randomUUID(), changedAt: at })
            .where(eq(draft.id, row.id));
          ctx.afterCommit.push(async () => ctx.refreshDraft?.(kind, id));
        },
      });
    }
    return places;
  });
}

export async function restriction(ctx: RunContext, place: Place) {
  const { kind, id, comment } = place;
  if (!place.allowed) return "denied";
  if (
    kind === "client" ||
    kind === "project" ||
    kind === "rules" ||
    kind === "playbook"
  )
    return;
  const subject =
    kind === "contact"
      ? "crm_contact"
      : kind === "comment"
        ? "task"
        : kind === "ideaComment"
          ? "idea"
          : kind;
  // Check access before classifying authors, even in the preview.
  if (!(await mayEdit(ctx.db, ctx.actor.id, subject, comment?.parent ?? id)))
    return "denied";
  if (comment?.otherAuthor) return "others";
}
