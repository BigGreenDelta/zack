import { and, eq, gt, inArray, isNull, like, ne, or, sql } from "drizzle-orm";
import { type Db, writeTransaction } from "./db/index.ts";
import { lineFile as file, lineWork as work } from "./db/schema-ours.ts";
import { maxLineSetSize } from "./file-limit.ts";
import { type Chat, LineError, lineOpen } from "./line.ts";
import { requireFilePeer } from "./line-file-messages.ts";
import {
  descriptor,
  displayName,
  LineFileError,
  type LineUpload,
  storeLineFile,
} from "./line-files.ts";
import {
  currentWork,
  workEnabled,
  workListener,
  workTarget,
} from "./line-work.ts";
import { scrubSecrets } from "./relay.ts";

type Source = {
  chat: Chat;
  link: string;
  thread?: string | null;
  ref: string;
};
type Upload = Pick<LineUpload, "name" | "mime" | "kind" | "part"> & {
  run: string;
};
type Verify = (db: Db) => Promise<void>;
const unknown = () => new LineError("unknown", "File not found.");
const size = () => new LineFileError("file_size");
const expired = () => new LineFileError("file_expired");
const incomingRef = (run: string, source: Source) =>
  [run.toLowerCase(), source.thread ?? "main", source.ref].join(":");

function checkWorkFiles() {
  if (!workEnabled() || process.env.ZACK_LINE_FILES === "off")
    throw new LineError("files_off", "File transfers are off.");
}

async function peers(db: Db, agentId: string) {
  checkWorkFiles();
  const listener = await workListener(db, agentId);
  requireFilePeer(agentId, !!listener);
  if (!lineOpen.bot) requireFilePeer("bot");
  if (!listener?.files || !lineOpen.bot?.workFiles)
    throw new LineError("files_unavailable", "File transfer is unavailable.");
}

// A bot stages parts before work/send creates the run. Never take an agent,
// member or source link ID from its metadata.
export async function putWorkFile(
  db: Db,
  verify: Verify,
  input: Upload & (Source | { agentId: string }),
  data: Buffer,
) {
  return writeTransaction(db, async (tx) => {
    await verify(tx);
    const { run, part, name, mime, kind } = input;
    const incoming = "chat" in input;
    const row = await currentWork(
      tx,
      run,
      incoming ? undefined : input.agentId,
    );
    const target = incoming ? await workTarget(tx, input) : row;
    if (!target?.sourceId || row?.done || row?.answer) throw unknown();
    const { link, agentId, sourceId } = target;
    const ref = incoming ? incomingRef(run, input) : run.toLowerCase();
    const direction = incoming ? "in" : "out";
    await peers(tx, agentId);
    const staged = await tx
      .select({
        part: file.part,
        size: file.size,
        source: file.sourceId,
        link: file.linkId,
        ref: file.ref,
        work: file.workId,
      })
      .from(file)
      .where(
        and(
          eq(file.direction, direction),
          incoming
            ? like(file.ref, `${run.toLowerCase()}:%`)
            : eq(file.workId, run),
        ),
      );
    if (
      staged.some(
        (s) => s.source !== sourceId || s.link !== link || s.ref !== ref,
      )
    )
      throw unknown();
    let retry = staged.find((s) => s.part === part);
    // A turn that ran again after a restart may write other bytes. Nothing
    // has seen the old ones yet, so take the new ones instead.
    if (retry && !incoming) {
      const [gone] = await tx
        .delete(file)
        .where(
          and(
            eq(file.workId, run),
            eq(file.direction, "out"),
            eq(file.part, part),
            or(
              ne(file.size, data.length),
              ne(file.name, displayName(name)),
              ne(file.mime, mime),
              ne(file.kind, kind),
              ne(file.data, data),
            ),
          ),
        )
        .returning({ id: file.id });
      if (gone) {
        staged.splice(staged.indexOf(retry), 1);
        retry = undefined;
      }
    }
    if (
      incoming &&
      (await tx.$count(work, eq(work.id, run))) &&
      (!row || !retry || retry.work !== run.toLowerCase())
    )
      throw unknown();
    if (
      !retry &&
      (staged.length >= 10 ||
        staged.reduce((n, s) => n + s.size, data.length) > maxLineSetSize)
    )
      throw size();
    return storeLineFile(tx, new Date(), {
      name,
      mime,
      kind,
      part,
      ref,
      data,
      direction,
      linkId: link,
      agentId,
      sourceId,
      workId: incoming ? undefined : run,
    });
  });
}

type Item = { id: string; part: string; caption: string };
export async function bindWorkFiles(
  db: Db,
  run: string,
  agentId: string,
  link: string,
  sourceId: string,
  ids: string[],
  source?: Source & { items: Item[] },
) {
  if (!ids.length || ids.length > 10) throw size();
  await peers(db, agentId);
  const rows = await db
    .select({
      id: file.id,
      part: file.part,
      size: file.size,
      expiresAt: file.expiresAt,
    })
    .from(file)
    .where(
      and(
        eq(file.linkId, link),
        eq(file.sourceId, sourceId),
        eq(file.agentId, agentId),
        eq(file.direction, source ? "in" : "out"),
        isNull(file.messageId),
        eq(file.ref, source ? incomingRef(run, source) : run.toLowerCase()),
        source ? isNull(file.workId) : eq(file.workId, run),
        inArray(file.id, ids),
      ),
    )
    .for("update");
  if (rows.length !== ids.length) throw unknown();
  if (rows.reduce((n, s) => n + s.size, 0) > maxLineSetSize) throw size();
  for (const row of rows) {
    const item = source?.items.find(
      (i) => i.id === row.id && i.part === row.part,
    );
    if (source && !item) throw unknown();
    if (Date.parse(row.expiresAt) <= Date.now()) throw expired();
    await db
      .update(file)
      .set({
        workId: run,
        caption: item ? scrubSecrets(item.caption) : "",
        expiresAt: sql`clock_timestamp() + interval '24 hours'`,
      })
      .where(eq(file.id, row.id));
  }
}

const bound = (run: string, direction: "in" | "out") =>
  and(
    eq(file.workId, run),
    eq(file.direction, direction),
    gt(file.expiresAt, sql`clock_timestamp()`),
  );

// Only expand the IDs selected by the committed request or answer.
export async function workAttachments(
  db: Db,
  run: string,
  direction: "in" | "out",
  ids: string[],
) {
  const rows = await db
    .select({ ...descriptor, expiresAt: file.expiresAt })
    .from(file)
    .where(and(bound(run, direction), inArray(file.id, ids)));
  if (rows.length !== ids.length) return { fileError: "file_expired" };
  const files = rows.map(({ expiresAt: _, ...item }) => item);
  files.sort((a, b) => ids.indexOf(a.id) - ids.indexOf(b.id));
  return {
    files,
    expiresAt: new Date(
      Math.min(...rows.map((r) => Date.parse(r.expiresAt))),
    ).toISOString(),
  };
}

export async function getWorkFile(
  db: Db,
  verify: Verify,
  run: string,
  id: string,
  reader: { agentId: string } | { chat: Chat },
) {
  return writeTransaction(db, async (tx) => {
    await verify(tx);
    checkWorkFiles();
    const incoming = "agentId" in reader;
    const row = await currentWork(
      tx,
      run,
      incoming ? reader.agentId : undefined,
    );
    if (
      !row ||
      row.done ||
      (incoming
        ? row.answer || !row.input?.files?.includes(id)
        : row.chat !== reader.chat.id ||
          !row.answer?.some((part) => part.files?.includes(id)))
    )
      throw unknown();
    const [item] = await tx
      .select({ data: file.data })
      .from(file)
      .where(
        and(
          bound(run, incoming ? "in" : "out"),
          eq(file.id, id),
          eq(file.linkId, row.link),
          eq(file.agentId, row.agentId),
        ),
      );
    if (!item) throw expired();
    return item.data;
  });
}
