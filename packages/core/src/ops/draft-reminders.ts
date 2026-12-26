import { t } from "@zack/i18n";
import { and, eq, isNull, lte } from "drizzle-orm";
import { mayEdit } from "../acl/recipients.ts";
import { isAreaOn } from "../areas.ts";
import * as s from "../db/schema.ts";
import { textDraft as d } from "../db/schema-ours.ts";
import { languageOfActor } from "../language.ts";
import type { RunContext } from "./define.ts";

/**
 * The card comes and goes without a history entry: whoever has it looks again.
 * The database removes it with the revision it was about (migration 0009).
 */
export function cardChanged(ctx: RunContext, who: string | null) {
  if (who)
    ctx.audit.events.push({
      entity: "inbox_item",
      id: "",
      op: "inbox.changed",
      actorId: null,
      audience: [who],
    });
}

/** An ordinary notice, once per idle spell. Only published titles go in it. */
export async function remindDrafts(
  ctx: RunContext,
  wiki: boolean,
  closingTask?: string,
) {
  const { db } = ctx;
  const due = await db
    .select({
      id: d.id,
      who: d.changedBy,
      docId: d.docId,
      taskId: d.taskId,
      title: s.doc.title,
      ideaId: d.ideaId,
      ideaNum: s.idea.num,
      ideaTitle: s.idea.title,
      assetId: d.assetId,
      assetTitle: s.asset.title,
      routineId: d.routineId,
      routineTitle: s.routine.title,
      contactId: d.contactId,
      contactName: s.crmContact.name,
      project: s.project.slug,
      num: s.task.num,
      role: s.actor.role,
    })
    .from(d)
    .innerJoin(s.actor, eq(s.actor.id, d.changedBy))
    .leftJoin(s.doc, eq(s.doc.id, d.docId))
    .leftJoin(s.task, eq(s.task.id, d.taskId))
    .leftJoin(s.idea, eq(d.ideaId, s.idea.id))
    .leftJoin(s.asset, eq(d.assetId, s.asset.id))
    .leftJoin(s.routine, eq(d.routineId, s.routine.id))
    .leftJoin(s.crmContact, eq(d.contactId, s.crmContact.id))
    .leftJoin(s.project, eq(s.crmContact.projectId, s.project.id))
    .where(
      and(
        closingTask ? undefined : isNull(d.remindedAt),
        closingTask
          ? eq(d.taskId, closingTask)
          : lte(
              d.changedAt,
              new Date(ctx.now.getTime() - 86400000).toISOString(),
            ),
        isNull(s.actor.disabledAt),
        isNull(s.doc.archivedAt),
        isNull(s.asset.archivedAt),
        isNull(s.project.archivedAt),
        isNull(s.routine.removedAt),
      ),
    );
  let count = 0;
  for (const row of due) {
    const {
      id,
      who,
      docId,
      taskId,
      num,
      role,
      ideaId,
      assetId,
      routineId,
      contactId,
      project,
      ideaNum,
    } = row;
    const title =
      row.title ??
      row.ideaTitle ??
      row.assetTitle ??
      row.routineTitle ??
      row.contactName;
    if (!who) continue;
    if (
      ideaId
        ? !(await isAreaOn(db, "ideas")) ||
          !(await mayEdit(db, who, "idea", ideaId))
        : assetId
          ? !(await isAreaOn(db, "asse")) ||
            !(await mayEdit(db, who, "asset", assetId))
          : routineId
            ? !(await mayEdit(db, who, "routine", routineId))
            : contactId
              ? !(await mayEdit(db, who, "crm_contact", contactId))
              : docId
                ? !wiki || !(await mayEdit(db, who, "doc", docId))
                : taskId
                  ? !(await mayEdit(db, who, "task", taskId))
                  : role !== "owner"
    )
      continue;
    const lang = await languageOfActor(db, who);
    const at = ctx.now.toISOString();
    await db
      .insert(s.inboxItem)
      .values({
        id,
        actorId: who,
        createdAt: at,
        kind: "notice",
        taskId,
        title: t(lang, "serverInbox.draftReminder", {
          title: title ?? (num ? `Z-${num}` : t(lang, "agentRules.title")),
        }),
        meta: {
          kind: "text_draft",
          docId,
          ...(ideaNum && { ideaNum }),
          ...(assetId && { assetId }),
          ...(routineId && { routineId }),
          ...(contactId && { contactId, project }),
        },
      })
      .onConflictDoUpdate({
        target: s.inboxItem.id,
        set: {
          createdAt: at,
          clearedAt: null,
          snoozedUntil: null,
          action: null,
        },
      });
    await db.update(d).set({ remindedAt: at }).where(eq(d.id, id));
    cardChanged(ctx, who);
    count++;
  }
  return count;
}
