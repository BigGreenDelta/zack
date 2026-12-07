import { and, eq, isNull } from "drizzle-orm";
import { z } from "zod";
import { writeTransaction } from "./db/index.ts";
import * as s from "./db/schema.ts";
import { found, validation } from "./errors.ts";
import { Audit } from "./events.ts";
import type { OpContext } from "./ops/define.ts";
import { stamp } from "./ops/fields.ts";

export const maxFileSize = 10 * 1024 * 1024;
export async function storeFile(
  ctx: OpContext,
  input: { name: string; mime: string; data: Buffer },
) {
  if (input.data.length > maxFileSize)
    validation("Files must be 10 MB or smaller.");
  const result = await writeTransaction(ctx.db, async (db) => {
    const audit = new Audit(db, {
      actorId: ctx.actor.id,
      via: ctx.via,
      at: stamp(ctx),
      op: "file.upload",
    });
    const { data: _data, ...metadata } = await audit.insert("file", {
      ...input,
      size: input.data.length,
      createdBy: ctx.actor.id,
    });
    await audit.flush("Uploaded file.");
    return { metadata, events: audit.events };
  });
  ctx.bus?.publish(result.events);
  return result.metadata;
}
export async function getFile(ctx: OpContext, id: string) {
  if (!z.uuid().safeParse(id).success) found(undefined, "File");
  const [file] = await ctx.db
    .select()
    .from(s.file)
    .where(and(eq(s.file.id, id), isNull(s.file.deletedAt)));
  return found(file, "File");
}
