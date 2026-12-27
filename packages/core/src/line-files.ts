import { and, eq, gt, inArray, isNull, lte, or, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import type { Db } from "./db/index.ts";
import { actor, relayMessage as message } from "./db/schema.ts";
import { lineFile as file, telegramLink as link } from "./db/schema-ours.ts";
import { maxFileSize } from "./file-limit.ts";
import { type LineContext, LineError } from "./line.ts";
import { scrubSecrets } from "./relay.ts";

export const maxIncomingFileSize = 20 * 1024 * 1024;
type Row = typeof file.$inferSelect;
type Pair = Pick<Row, "linkId" | "agentId" | "direction"> & {
  memberId: string;
};
export type LineUpload = Pair &
  Pick<Row, "ref" | "part" | "name" | "mime" | "kind" | "data">;
export type LineFileItem = Pick<Row, "id" | "part" | "caption" | "forwarded">;
export type LineFileDescriptor = LineFileItem &
  Pick<Row, "name" | "mime" | "kind" | "size">;
// The bot knows the message. Its sender identifies the agent.
export type LineFileRead = {
  memberId: string;
  linkId: string;
  messageId: string;
} & (
  | { direction: "in"; agentId: string }
  | { direction: "out"; agentId?: string }
);

export class LineFileError extends Error {
  constructor(public reason: "file_expired" | "file_size") {
    super(reason);
  }
}

const unknown = () => new LineError("unknown", "File not found.");
const expired = () => new LineFileError("file_expired");

// A database error can include the query parameters, even the whole upload.
async function privateWrite<T>(run: () => Promise<T>) {
  try {
    return await run();
  } catch (error) {
    if (error instanceof LineError || error instanceof LineFileError)
      throw error;
    throw new LineError("internal", "Could not store the file.");
  }
}

export function displayName(raw: string) {
  const name = (raw.split(/[\\/]/).pop() ?? "")
    .replace(/^([a-z]:)/i, "")
    .replace(/[\p{Cc}\p{Bidi_Control}]/gu, "")
    .trim();
  return !name || name === "." || name === ".."
    ? "file"
    : Array.from(name).slice(0, 120).join("");
}

const person = alias(actor, "person");
const agent = alias(actor, "agent");
function current({
  linkId,
  memberId,
  agentId,
}: {
  linkId: string;
  memberId: string;
  agentId?: string;
}) {
  return and(
    eq(link.id, linkId),
    eq(link.kind, "private"),
    eq(link.actorId, memberId),
    eq(person.kind, "human"),
    isNull(person.disabledAt),
    isNull(person.removedAt),
    eq(agent.kind, "agent"),
    agentId === undefined ? undefined : eq(agent.id, agentId),
    isNull(agent.disabledAt),
    isNull(agent.removedAt),
  );
}

/** Serialize a put with unlink and with other puts on this link. */
async function lockPair(db: Db, pair: Pair) {
  if (!pair.agentId) throw unknown();
  const [row] = await db
    .select({ id: link.id })
    .from(link)
    .innerJoin(person, eq(person.id, link.actorId))
    .innerJoin(agent, eq(agent.ownerId, person.id))
    .where(current(pair))
    .for("update", { of: link });
  if (!row) throw unknown();
}

export async function stageLineFile(ctx: LineContext, input: LineUpload) {
  return privateWrite(() =>
    ctx.db.transaction(async (db) => {
      await lockPair(db, input);
      if (input.direction === "out" && input.part !== "1") throw unknown();
      return storeLineFile(db, ctx.now, input);
    }),
  );
}

export async function storeLineFile(
  db: Db,
  now: Date,
  input: Omit<LineUpload, "memberId"> & { sourceId?: string; workId?: string },
) {
  const { linkId, agentId, direction, ref, part, mime, kind, data } = input;
  const size = data.length;
  if (!size || size > (direction === "in" ? maxIncomingFileSize : maxFileSize))
    throw new LineFileError("file_size");

  const name = displayName(input.name);
  // Compare a retry inside the database. Never return the bytes or extend its life.
  const [row] = await db
    .insert(file)
    .values({
      linkId,
      sourceId: input.sourceId,
      workId: input.workId,
      agentId,
      direction,
      ref,
      part,
      name,
      mime,
      kind,
      data,
      size,
      expiresAt: new Date(+now + 3_600_000).toISOString(),
    })
    .onConflictDoUpdate({
      target: [file.linkId, file.direction, file.ref, file.part],
      set: { size },
      setWhere: and(
        input.sourceId
          ? eq(file.sourceId, input.sourceId)
          : isNull(file.sourceId),
        eq(file.agentId, agentId),
        eq(file.name, name),
        eq(file.mime, mime),
        eq(file.kind, kind),
        eq(file.size, size),
        sql`${file.data} = excluded.data`,
      ),
    })
    .returning({ id: file.id, size: file.size, expiresAt: file.expiresAt });
  if (!row) throw unknown();
  if (Date.parse(row.expiresAt) <= +now) throw expired();
  return { id: row.id, size: row.size };
}

/** Only a file notice from the right door, in this pair's actual DM. */
function notice(db: Db, scope: LineFileRead) {
  const incoming = scope.direction === "in";
  if (incoming && !scope.agentId) throw unknown();
  return db
    .select({
      id: message.id,
      agentId: sql<string>`${agent.id}`.as("notice_agent"),
      ref: sql<string>`${message.metadata}->>'ref'`.as("notice_ref"),
      parts: sql<string>`${message.metadata}->>'parts'`.as("parts"),
      expiresAt: sql<string>`${message.createdAt} + interval '24 hours'`
        .mapWith(file.expiresAt)
        .as("notice_expires_at"),
    })
    .from(message)
    .innerJoin(link, eq(link.id, scope.linkId))
    .innerJoin(person, eq(person.id, link.actorId))
    .innerJoin(agent, eq(agent.ownerId, person.id))
    .where(
      and(
        current(scope),
        eq(message.id, scope.messageId),
        eq(message.senderId, incoming ? person.id : agent.id),
        eq(message.recipientId, incoming ? agent.id : person.id),
        sql`${message.channel} = 'dm:' || least(${person.id}, ${agent.id}) || ':' || greatest(${person.id}, ${agent.id})`,
        sql`${message.metadata}->>'via' = ${incoming ? "telegram" : "line"}`,
        sql`${message.metadata}->>'link' = ${scope.linkId}`,
        sql`${message.metadata}->>'files' = '1'`,
      ),
    )
    .as("notice");
}

function parts(items: LineFileItem[]) {
  return items
    .map(({ part }) => part)
    .sort((a, b) => a.length - b.length || a.localeCompare(b))
    .join(",");
}

/** Call inside the transaction that wrote the notice. A refusal rolls it back. */
export async function bindLineFiles(
  ctx: LineContext,
  scope: Pair & { messageId: string; ref: string },
  items: LineFileItem[],
) {
  if (!items.length || items.length > (scope.direction === "in" ? 10 : 1))
    throw new LineFileError("file_size");
  if (new Set(items.map((item) => item.part)).size !== items.length)
    throw unknown();
  return privateWrite(() =>
    ctx.db.transaction(async (db) => {
      await lockPair(db, scope);
      const [dm] = await db.select().from(notice(db, scope));
      if (!dm || dm.ref !== scope.ref || dm.parts !== parts(items))
        throw unknown();
      if (Date.parse(dm.expiresAt) <= +ctx.now) throw expired();
      const rows = await db
        .select({ id: file.id, part: file.part, expiresAt: file.expiresAt })
        .from(file)
        .where(
          and(
            eq(file.linkId, scope.linkId),
            eq(file.agentId, scope.agentId),
            eq(file.direction, scope.direction),
            eq(file.ref, scope.ref),
            isNull(file.messageId),
            inArray(
              file.id,
              items.map(({ id }) => id),
            ),
          ),
        )
        .for("update");
      if (rows.length !== items.length) throw unknown();
      let redacted = false;
      for (const item of items) {
        const row = rows.find(
          (row) => row.id === item.id && row.part === item.part,
        );
        if (!row) throw unknown();
        if (Date.parse(row.expiresAt) <= +ctx.now) throw expired();
        const caption = scrubSecrets(item.caption.replaceAll("\0", ""));
        if (caption !== item.caption) redacted = true;
        await db
          .update(file)
          .set({
            messageId: dm.id,
            expiresAt: dm.expiresAt,
            caption,
            forwarded: item.forwarded,
          })
          .where(eq(file.id, row.id));
      }
      return { redacted };
    }),
  );
}

function bound(dm: ReturnType<typeof notice>, scope: LineFileRead) {
  return and(
    eq(file.messageId, dm.id),
    eq(file.agentId, dm.agentId),
    eq(file.linkId, scope.linkId),
    eq(file.direction, scope.direction),
    eq(file.ref, dm.ref),
  );
}

export const descriptor = {
  id: file.id,
  part: file.part,
  name: file.name,
  mime: file.mime,
  kind: file.kind,
  size: file.size,
  caption: file.caption,
  forwarded: file.forwarded,
};

export async function lineFileMetadata(ctx: LineContext, scope: LineFileRead) {
  const dm = notice(ctx.db, scope);
  const rows = await ctx.db
    .select({
      item: descriptor,
      parts: dm.parts,
      expiresAt: dm.expiresAt,
    })
    .from(dm)
    .leftJoin(
      file,
      and(bound(dm, scope), gt(file.expiresAt, ctx.now.toISOString())),
    )
    .orderBy(sql`length(${file.part})`, file.part);
  const first = rows[0];
  if (!first) throw unknown();
  if (Date.parse(first.expiresAt) <= +ctx.now) throw expired();
  const files: LineFileDescriptor[] = rows.flatMap(({ item }) =>
    item ? [item] : [],
  );
  if (!files.length || first.parts !== parts(files)) throw unknown();
  return { files, expiresAt: new Date(first.expiresAt).toISOString() };
}

/** One file under the server's transfer lock. Recheck everything after waiting. */
export async function lineFileBytes(
  ctx: LineContext,
  scope: LineFileRead,
  id: string,
) {
  const dm = notice(ctx.db, scope);
  const [row] = await ctx.db
    .select({ data: file.data, expiresAt: dm.expiresAt })
    .from(dm)
    .leftJoin(
      file,
      and(
        bound(dm, scope),
        eq(file.id, id),
        gt(file.expiresAt, ctx.now.toISOString()),
      ),
    );
  if (!row) throw unknown();
  if (Date.parse(row.expiresAt) <= +ctx.now) throw expired();
  if (!row.data) throw unknown();
  return row.data;
}

export async function deleteExpiredLineFiles(db: Db, now: Date) {
  await db.delete(file).where(lte(file.expiresAt, now.toISOString()));
}

/** An actor kept for history never triggers a cascading delete. */
export async function deleteActorLineFiles(db: Db, id: string) {
  const owned = db
    .select({ id: link.id })
    .from(link)
    .where(eq(link.actorId, id));
  await db
    .delete(file)
    .where(
      or(
        eq(file.agentId, id),
        inArray(file.linkId, owned),
        inArray(file.sourceId, owned),
      ),
    );
}
