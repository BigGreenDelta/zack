import { and, eq, isNull } from "drizzle-orm";
import { mayEdit } from "../acl/recipients.ts";
import { areaDisabled, isAreaOn } from "../areas.ts";
import * as s from "../db/schema.ts";
import { textDraft as d } from "../db/schema-ours.ts";
import { forbidden, found, maxLengthMessage, validation } from "../errors.ts";
import { scrubSecrets } from "../relay.ts";
import { fieldLimits } from "../text-limits.ts";
import { assetUpdate } from "./assets.ts";
import type { RunContext } from "./define.ts";
import { ideaUpdate } from "./ideas.ts";
import { getAsset } from "./portfolio-fields.ts";
import { getRoutine, routineUpdate } from "./routines.ts";

export const noteKinds = ["idea", "contact", "asset", "routine"] as const;
export type NoteKind = (typeof noteKinds)[number];

export function checkNote(kind: string, text: string) {
  const limit =
    kind === "contact"
      ? fieldLimits.crmText
      : kind === "asset"
        ? fieldLimits.assetNotes
        : undefined;
  if (limit && text.length > limit)
    validation(maxLengthMessage(limit, text.length));
  if (kind === "contact" && text.includes("\0"))
    validation("Invalid contact notes.");
  return kind === "contact" ? scrubSecrets(text) : text;
}

export async function openNote(ctx: RunContext, kind: NoteKind, id: string) {
  const { db } = ctx;
  const area = kind === "asset" ? "asse" : kind === "idea" ? "ideas" : null;
  if (area && !(await isAreaOn(db, area))) throw areaDisabled(area);
  if (
    !(await mayEdit(
      db,
      ctx.actor.id,
      kind === "contact" ? "crm_contact" : kind,
      id,
    ))
  )
    forbidden("Editing this text requires Edit.");
  switch (kind) {
    case "idea": {
      const row = found(
        await db.query.idea.findFirst({ where: eq(s.idea.id, id) }),
        "Idea",
      );
      return {
        key: { ideaId: id },
        where: eq(d.ideaId, id),
        published: row.notesMd ?? "",
        publish: async (text: string) => {
          await ideaUpdate.run(ctx, { id: row.num, notesMd: text || null });
          return text;
        },
      };
    }
    case "asset": {
      const row = await getAsset(ctx, id);
      return {
        key: { assetId: id },
        where: eq(d.assetId, id),
        published: row.notes,
        publish: async (text: string) => {
          await assetUpdate.run(ctx, { id, notes: text });
          return text;
        },
      };
    }
    case "routine": {
      const row = await getRoutine(ctx, id);
      return {
        key: { routineId: id },
        where: eq(d.routineId, id),
        published: row.body,
        publish: async (text: string) => {
          await routineUpdate.run(ctx, { id, body: text });
          return text;
        },
      };
    }
    case "contact": {
      // CRM writes have their own transaction wrapper. We already hold the
      // write lock. Keep its project filter, redaction and timestamp here.
      const c = s.crmContact;
      const [row] = await db
        .select({ notes: c.notes })
        .from(c)
        .innerJoin(s.project, eq(s.project.id, c.projectId))
        .where(and(eq(c.id, id), isNull(s.project.archivedAt)));
      return {
        key: { contactId: id },
        where: eq(d.contactId, id),
        published: found(row, "Contact").notes ?? "",
        publish: async (text: string) => {
          const notes = checkNote(kind, text);
          await db
            .update(c)
            .set({ notes: notes || null, updatedAt: ctx.now })
            .where(eq(c.id, id));
          return notes;
        },
      };
    }
  }
}
