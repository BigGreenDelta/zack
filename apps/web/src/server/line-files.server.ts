import { OpError } from "@zack/core";
import { z } from "zod";
import {
  fileAnswerRef,
  fileTransferMs,
  maxFileSize,
} from "../../../../packages/core/src/file-limit";
import {
  answerInput,
  type Chat,
  excerptInput,
  isLineCredential,
  type LineContext,
  LineError,
  type Listener,
  linkOfChat,
  linkOfMember,
  noCredential,
  sendInput,
} from "../../../../packages/core/src/line";
import {
  answerLineFile,
  answerLineText,
  fileSet,
  prepareLineFiles,
  putLineFile,
  sendLineFiles,
} from "../../../../packages/core/src/line-file-messages";
import {
  type LineFileError,
  lineFileBytes,
  maxIncomingFileSize,
} from "../../../../packages/core/src/line-files";
import {
  getWorkFile,
  putWorkFile,
} from "../../../../packages/core/src/line-work-files";
import { boundedBody } from "./http.server";
import { fileTurn, uploadPlace } from "./turns";

export const filesEnabled = () => process.env.ZACK_LINE_FILES !== "off";
const binary = "application/octet-stream";
const uuid = z.guid();
const part = z.string().regex(/^[1-9]\d{0,19}$/);
const chat = z.strictObject({ kind: z.literal("private"), id: part });
const turn = {
  chat,
  thread: sendInput.shape.thread,
  model: sendInput.shape.model,
  effort: sendInput.shape.effort,
  linkId: uuid,
  ref: z.string().regex(/^(?:[1-9]\d{0,19}|a\.[\w.-]{1,62})$/),
};
const prepare = z.strictObject({
  ...turn,
  parts: z.array(part),
  replyTo: uuid.optional(),
  replyPart: part.optional(),
});
const file = {
  name: z.string(),
  mime: z
    .string()
    .max(255)
    .regex(/^[\w.+-]+\/[\w.+-]+$/),
  kind: z.enum(["photo", "document"]),
};
const workGet = z.strictObject({ run: uuid, id: uuid });
const workPut = z.strictObject({
  ...file,
  run: uuid,
  part: z.string().regex(/^[1-9]\d{0,15}$/),
  name: z
    .string()
    .min(1)
    .regex(/^[^\p{Cs}]*$/u),
});
const groupPut = workPut.extend({
  chat,
  link: uuid,
  thread: turn.thread,
  ref: z.string().regex(/^[1-9]\d{0,15}$/),
});
const put = z.strictObject({ ...turn, ...file, agentId: uuid, part });
const send = z.strictObject({
  ...excerptInput,
  ...turn,
  agentId: uuid,
  replyTo: uuid.optional(),
  items: z.array(
    z.strictObject({
      id: uuid,
      part,
      caption: z.string(),
      forwarded: z.boolean(),
    }),
  ),
});
const get = z.strictObject({ linkId: uuid, messageId: uuid, id: uuid });
const botGet = get.extend({ chat });
const answer = {
  linkId: uuid,
  replyTo: uuid,
  ref: answerInput.shape.ref,
  used: answerInput.shape.used,
};
const attachment = z
  .strictObject({ ...answer, ...file, set: fileSet.optional() })
  .refine(({ ref, replyTo, set }) => ref === fileAnswerRef(replyTo, set));
const text = z
  .strictObject({
    ...answer,
    private: z.literal(true).optional(),
    question: answerInput.shape.question,
    format: answerInput.shape.format,
    resume: answerInput.shape.resume,
    text: z
      .string()
      .transform((s) => s.replaceAll("\0", ""))
      .pipe(answerInput.shape.text),
  })
  .refine(
    ({ ref, replyTo }) =>
      ref.startsWith(`${replyTo}.`) &&
      /^[1-9]\d*$/.test(ref.slice(replyTo.length + 1)),
  );

// i18n-ignore-start: stable agent or HTTP protocol text
const input = () => new LineError("input", "Invalid file request.");
const unknown = () => new LineError("unknown", "File not found.");
const size = () => new LineError("file_size", "Invalid file size or count.");
export function fileFailure(error: LineFileError) {
  return error.reason === "file_size"
    ? size()
    : new LineError("file_expired", "The file expired.");
}
function enabled() {
  if (!filesEnabled())
    throw new LineError("files_off", "File transfers are off.");
}
// i18n-ignore-end

function album(ref: string, parts: string[]) {
  if (!parts.length || parts.length > 10) throw size();
  if (
    new Set(parts).size !== parts.length ||
    (!ref.startsWith("a.") && (parts.length !== 1 || ref !== parts[0]))
  )
    throw input();
}

// Neither JSON syntax errors nor validation errors may quote a private field.
function parse<T extends z.ZodType>(bytes: Buffer, shape: T) {
  try {
    const raw = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    return shape.parse(JSON.parse(raw));
  } catch {
    throw input();
  }
}
async function json<T extends z.ZodType>(request: Request, shape: T) {
  if (
    !/^application\/json(?:\s*;|$)/i.test(
      request.headers.get("content-type") ?? "",
    )
  )
    throw input();
  return parse(await boundedBody(request, 64 * 1024), shape);
}

function metadata<T extends z.ZodType>(request: Request, shape: T) {
  const raw = request.headers.get("x-line-meta") ?? "";
  if (
    request.headers.get("content-type")?.toLowerCase() !== binary ||
    (request.headers.get("content-encoding") ?? "identity").toLowerCase() !==
      "identity" ||
    !raw ||
    raw.length > 4096 ||
    !/^[\w-]+$/.test(raw)
  )
    throw input();
  const bytes = Buffer.from(raw, "base64url");
  if (bytes.toString("base64url") !== raw) throw input();
  return parse(bytes, shape);
}

// A lost connection can outlive the listener's next attempt.
const uploading = new Map<string, AbortController>();
function latestUpload(key: string) {
  const current = new AbortController();
  // i18n-ignore: stable agent or HTTP protocol text
  uploading.get(key)?.abort(new LineError("slow_down", "Upload replaced."));
  uploading.set(key, current);
  return {
    signal: current.signal,
    [Symbol.dispose]() {
      if (uploading.get(key) === current) uploading.delete(key);
    },
  };
}

async function upload<T>(
  request: Request,
  limit: number,
  write: (data: Buffer, signal: AbortSignal) => Promise<T>,
  uploadKey?: string,
) {
  const length = request.headers.get("content-length");
  if (length !== null && !/^\d+$/.test(length)) throw input();
  const declared = length === null ? undefined : Number(length);
  if (declared !== undefined && (!declared || declared > limit)) throw size();

  using latest = uploadKey ? latestUpload(uploadKey) : undefined;
  using _place = await uploadPlace(request);
  const signal = AbortSignal.any([
    request.signal,
    ...(latest ? [latest.signal] : []),
    AbortSignal.timeout(fileTransferMs),
  ]);
  const data = await boundedBody(
    request,
    declared ?? limit,
    undefined,
    signal,
  ).catch((error) => {
    if (error instanceof OpError && error.code === "validation") throw size();
    throw error;
  });
  if (!data.length || (declared !== undefined && data.length !== declared))
    throw size();
  using _turn = await fileTurn(data.length);
  signal.throwIfAborted();
  return await write(data, signal);
}

function download(data: Buffer) {
  return new Response(
    data.buffer instanceof ArrayBuffer
      ? new Uint8Array(data.buffer, data.byteOffset, data.length)
      : new Uint8Array(data),
    {
      headers: {
        "content-type": binary,
        "content-length": String(data.length),
        "cache-control": "no-store, no-transform",
        "x-content-type-options": "nosniff",
      },
    },
  );
}

const now = (ctx: LineContext) => ({ ...ctx, now: new Date() });

/** Called after the first credential check. Repeat it after reads and waits. */
export async function botFile(
  ctx: LineContext,
  request: Request,
  route: string,
  credential: string,
) {
  enabled();
  const verify = async (db: LineContext["db"]) => {
    if (!(await isLineCredential(db, credential))) throw noCredential();
  };
  const linked = async (chat: Chat, linkId: string) => {
    if (!(await isLineCredential(ctx.db, credential))) throw noCredential();
    const one = await linkOfChat(now(ctx), chat);
    if (one.link.id !== linkId) throw unknown();
    enabled();
    return one;
  };
  switch (route) {
    case "POST files/prepare": {
      const { chat, ...fields } = await json(request, prepare);
      album(fields.ref, fields.parts);
      const one = await linked(chat, fields.linkId);
      return prepareLineFiles(now(ctx), one, fields);
    }
    case "POST files/put": {
      const meta = metadata(request, z.union([put, groupPut]));
      if ("run" in meta)
        return upload(request, maxIncomingFileSize, (data) =>
          putWorkFile(ctx.db, verify, meta, data),
        );
      const { chat, ...fields } = meta;
      album(fields.ref, [fields.part]);
      await linked(chat, fields.linkId);
      return upload(request, maxIncomingFileSize, async (data) => {
        const one = await linked(chat, fields.linkId);
        return putLineFile(now(ctx), one, { ...fields, data });
      });
    }
    case "POST files/send": {
      const { chat, ...fields } = await json(request, send);
      album(
        fields.ref,
        fields.items.map((item) => item.part),
      );
      if (
        new Set(fields.items.map((item) => item.id)).size !==
        fields.items.length
      )
        throw input();
      const one = await linked(chat, fields.linkId);
      return sendLineFiles(now(ctx), one, fields);
    }
    case "POST files/get": {
      const input = await json(
        request,
        z.union([botGet, workGet.extend({ chat })]),
      );
      using _turn = await fileTurn(maxFileSize);
      request.signal.throwIfAborted();
      if ("run" in input)
        return download(
          await getWorkFile(ctx.db, verify, input.run, input.id, {
            chat: input.chat,
          }),
        );
      const { linkId, messageId, id } = input;
      const { member } = await linked(input.chat, linkId);
      const data = await lineFileBytes(
        now(ctx),
        { memberId: member.id, linkId, messageId, direction: "out" },
        id,
      );
      return download(data);
    }
    default:
      throw unknown();
  }
}

export async function agentFile(
  ctx: LineContext,
  request: Request,
  route: string,
  listener: Listener,
  verify: (db?: LineContext["db"]) => Promise<void>,
) {
  const { person, agent } = listener;
  const check = async (linkId: string) => {
    await verify();
    if ((await linkOfMember(now(ctx), person.id))?.link.id !== linkId)
      throw unknown();
    if (route !== "POST agent/files/text") enabled();
  };
  if (route !== "POST agent/files/text") enabled();
  switch (route) {
    case "POST agent/files/get": {
      const input = await json(request, z.union([get, workGet]));
      using _turn = await fileTurn(maxFileSize);
      request.signal.throwIfAborted();
      if ("run" in input)
        return download(
          await getWorkFile(ctx.db, verify, input.run, input.id, {
            agentId: agent.id,
          }),
        );
      const { linkId, messageId, id } = input;
      await check(linkId);
      const data = await lineFileBytes(
        now(ctx),
        {
          memberId: person.id,
          agentId: agent.id,
          linkId,
          messageId,
          direction: "in",
        },
        id,
      );
      return download(data);
    }
    case "POST agent/files/put": {
      const meta = metadata(request, workPut);
      return upload(request, maxFileSize, (data) =>
        putWorkFile(ctx.db, verify, { ...meta, agentId: agent.id }, data),
      );
    }
    case "POST agent/files/answer": {
      const fields = metadata(request, attachment);
      await check(fields.linkId);
      return upload(
        request,
        maxFileSize,
        async (data, signal) => {
          await check(fields.linkId);
          signal.throwIfAborted();
          return answerLineFile(now(ctx), listener, { ...fields, data });
        },
        `${agent.id}:${fields.ref}`,
      );
    }
    case "POST agent/files/text": {
      const fields = await json(request, text);
      await check(fields.linkId);
      return answerLineText(now(ctx), listener, fields);
    }
    default:
      throw unknown();
  }
}
