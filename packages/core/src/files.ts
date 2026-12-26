import { and, eq, isNull } from "drizzle-orm";
import { z } from "zod";
import { onlyInClosedDraft } from "./acl/files.ts";
import { areaDisabled, isAreaOn } from "./areas.ts";
import { writeTransaction } from "./db/index.ts";
import * as s from "./db/schema.ts";
import { found, validation } from "./errors.ts";
import { Audit } from "./events.ts";
import { maxFileSize, tooLargeText } from "./file-limit.ts";
import type { OpContext, RunContext } from "./ops/define.ts";
import { mayReadDrafts } from "./ops/draft-read.ts";
import { stamp } from "./ops/fields.ts";
import { currentWriter } from "./ops/people.ts";
import { isTimeOwner } from "./time/access.ts";

export { maxFileSize };

type Upload = { name: string; mime: string; data: Buffer; ownerOnly?: boolean };
async function insertFile(ctx: OpContext, audit: Audit, input: Upload) {
  if (input.data.length > maxFileSize) validation(tooLargeText(maxFileSize));
  const { data: _data, ...metadata } = await audit.insert("file", {
    ...input,
    size: input.data.length,
    createdBy: ctx.actor.id,
  });
  return metadata;
}
export function saveAuditedFile(ctx: RunContext, input: Upload) {
  return insertFile(ctx, ctx.audit, input);
}
export async function storeFile(
  ctx: OpContext,
  input: { name: string; mime: string; data: Buffer },
) {
  const result = await writeTransaction(ctx.db, async (db) => {
    await currentWriter(ctx, db, "file upload", "write");
    const audit = new Audit(db, {
      actorId: ctx.actor.id,
      via: ctx.via,
      at: stamp(ctx),
      op: "file.upload",
    });
    const metadata = await insertFile(ctx, audit, input);
    await audit.flush("Uploaded file.");
    return { metadata, events: audit.events };
  });
  ctx.bus?.publish(result.events);
  return result.metadata;
}
/** For the server's own planning, before it reads a file; no rights checked. */
export async function fileSize(ctx: OpContext, id: string) {
  if (!z.uuid().safeParse(id).success) return 0;
  const [file] = await ctx.db
    .select({ size: s.file.size })
    .from(s.file)
    .where(eq(s.file.id, id));
  return file?.size ?? 0;
}
export async function getFile(ctx: OpContext, id: string) {
  if (!z.uuid().safeParse(id).success) found(undefined, "File");
  const [{ file, closed } = {}] = await ctx.db
    .select({
      file: s.file,
      closed: onlyInClosedDraft(ctx.actor.id, mayReadDrafts(ctx)),
    })
    .from(s.file)
    .where(and(eq(s.file.id, id), isNull(s.file.deletedAt)));
  if (file && !(await isAreaOn(ctx.db, "time"))) {
    const [exported] = await ctx.db
      .select({ id: s.event.id })
      .from(s.event)
      .where(
        and(
          eq(s.event.op, "time.export"),
          eq(s.event.entity, "file"),
          eq(s.event.entityId, id),
        ),
      )
      .limit(1);
    if (exported) throw areaDisabled("time");
  }
  return found(
    closed || (file?.ownerOnly && !(await isTimeOwner(ctx))) ? undefined : file,
    "File",
  );
}
