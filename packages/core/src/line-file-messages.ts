import { t } from "@zack/i18n";
import { and, eq, inArray, isNull, sql } from "drizzle-orm";
import { z } from "zod";
import type { Db } from "./db/index.ts";
import { actor, relayMessage as message } from "./db/schema.ts";
import { lineFile } from "./db/schema-ours.ts";
import {
  fileAnswerRef,
  type LineFileSet,
  lineFileWaitMs,
  maxLineSetSize,
} from "./file-limit.ts";
import { languageOfActor } from "./language.ts";
import {
  answering,
  fromListener,
  fromTelegram,
  inTurn,
  isOnline,
  type LineContext,
  LineError,
  type Linked,
  type Listener,
  lineOpen,
  lineReceipt,
  lineTiming,
  messageById,
  ownAgents,
  reachable,
  repeated,
  replyAgent,
  selectedExcerpt,
  store,
  whileLinked,
} from "./line.ts";
import {
  bindLineFiles,
  LineFileError,
  type LineFileItem,
  type LineUpload,
  stageLineFile,
} from "./line-files.ts";
import type { LinePick, LineUsed } from "./line-model.ts";
import type { LineQuestion } from "./line-question.ts";
import { dmChannel, scrubSecrets } from "./relay.ts";

type Turn = LinePick & { linkId: string; ref: string; thread?: string | null };
type Prepare = Turn & { parts: string[]; replyTo?: string; replyPart?: string };
type Upload = Pick<LineUpload, "name" | "mime" | "kind" | "data">;
type Put = Turn & Upload & { agentId: string; part: string };
type Send = Turn & {
  excerpt?: string;
  excerptRef?: string;
  agentId: string;
  replyTo?: string;
  items: LineFileItem[];
};
export const fileSet = z
  .strictObject({
    n: z.number().int().min(1),
    of: z.number().int().min(2).max(10),
  })
  .refine(({ n, of }) => n <= of);

type TextAnswer = {
  private?: true;
  text: string;
  resume?: boolean;
  format?: "md";
  question?: LineQuestion;
};
type Answer = { linkId: string; ref: string; replyTo: string; used?: LineUsed };
type Route = { agentId: string; replyTo?: string };
type Receipt = Awaited<ReturnType<typeof lineReceipt>> & { parts: string[] };

const unavailable = () =>
  new LineError("files_unavailable", "File transfer is unavailable.");
const unknown = () => new LineError("unknown", "Message not found.");

async function notice(db: Db, personId: string) {
  return t(await languageOfActor(db, personId), "line.fileNotice");
}

// The relay keeps at most 200 characters per mark.
function ordered(parts: string[]) {
  if (!parts.length || parts.length > 10 || parts.join(",").length > 200)
    throw new LineFileError("file_size");
  if (
    new Set(parts).size !== parts.length ||
    parts.some((part) => !/^[1-9]\d{0,19}$/.test(part))
  )
    throw unknown();
  return [...parts].sort((a, b) => a.length - b.length || a.localeCompare(b));
}

/** Replies to a member's own message still work after the files expire. */
async function replyId(db: Db, { link, member }: Linked, input: Prepare) {
  const { replyTo, replyPart } = input;
  if (!replyPart) return replyTo;
  const rows = await db
    .select({ id: message.id })
    .from(message)
    .where(
      and(
        eq(message.senderId, member.id),
        sql`${message.metadata}->>'via' = ${fromTelegram}`,
        sql`${message.metadata}->>'link' = ${link.id}`,
        sql`(${message.metadata}->>'ref' = ${replyPart} or ${replyPart} = any(string_to_array(${message.metadata}->>'parts', ',')))`,
      ),
    )
    .limit(2);
  if (rows.length !== 1 || (replyTo && replyTo !== rows[0].id)) throw unknown();
  return rows[0].id;
}

/** A replay after a partial upload keeps the original agent. */
async function stagedAgent(db: Db, { linkId, ref }: Turn) {
  const [row] = await db
    .select({ agentId: lineFile.agentId })
    .from(lineFile)
    .where(
      and(
        eq(lineFile.linkId, linkId),
        eq(lineFile.direction, "in"),
        eq(lineFile.ref, ref),
      ),
    )
    .limit(1);
  return row?.agentId;
}

export function requireFilePeer(id: string, online = true) {
  const peer = id === "bot" ? lineOpen.bot : lineOpen.agents.get(id);
  if (peer && !peer.files) throw unavailable();
  if (peer && online) return;
  const since = lineOpen.fileClosed.get(id) ?? lineTiming.startedAt;
  if (Date.now() - since < lineFileWaitMs)
    throw new LineError("slow_down", "Waiting for the other end of the line.");
  throw unavailable();
}

async function available(db: Db, memberId: string, agentId: string) {
  requireFilePeer(agentId, await isOnline(db, agentId, memberId));
}

export async function putLineFile(
  ctx: LineContext,
  { link, member }: Linked,
  input: Put,
): Promise<{ id: string; size: number }> {
  if (link.id !== input.linkId || link.actorId !== member.id) throw unknown();
  const { linkId, agentId, ref, part, data, name, mime, kind } = input;
  ordered([part]);
  return whileLinked(
    ctx,
    link,
    async (ctx) => {
      const pinned = await stagedAgent(ctx.db, input);
      if (pinned && pinned !== agentId) throw unknown();
      if (
        !(await ownAgents(ctx.db, member.id)).some(
          (agent) => agent.id === agentId,
        )
      )
        throw unknown();
      await available(ctx.db, member.id, agentId);
      return stageLineFile(ctx, {
        memberId: member.id,
        direction: "in",
        linkId,
        agentId,
        ref,
        part,
        name,
        mime,
        kind,
        data,
      });
    },
    unknown,
  );
}

export async function prepareLineFiles(
  ctx: LineContext,
  linked: Linked,
  input: Prepare,
): Promise<Route | Receipt> {
  return incoming(ctx, linked, input);
}

export async function sendLineFiles(
  ctx: LineContext,
  linked: Linked,
  input: Send,
): Promise<Receipt> {
  const result = await incoming(ctx, linked, input);
  if (!("id" in result)) throw unknown();
  return result;
}

async function incoming(
  ctx: LineContext,
  { link, member }: Linked,
  input: Prepare | Send,
): Promise<Route | Receipt> {
  const { linkId, ref } = input;
  if (link.id !== linkId || link.actorId !== member.id) throw unknown();
  const send = "items" in input;
  const parts = ordered(
    send ? input.items.map((item) => item.part) : input.parts,
  );
  return inTurn(member.id, async () => {
    const result = await whileLinked(
      ctx,
      link,
      async (ctx, current) => {
        const { db } = ctx;
        const agents = await ownAgents(db, member.id);
        const before = await repeated(ctx, member.id, {
          via: fromTelegram,
          link: linkId,
          ref,
        });
        if (before) {
          const agent = agents.find((one) => one.id === before.recipientId);
          if (
            !agent ||
            before.channel !== dmChannel(member.id, agent.id) ||
            before.metadata.files !== "1" ||
            (send && input.agentId !== agent.id)
          )
            throw unknown();
          const redacted =
            send &&
            input.items.some(
              ({ caption }) =>
                scrubSecrets(caption.replaceAll("\0", "")) !== caption,
            );
          return {
            id: before.id,
            online: await reachable(db, agent.id, member.id),
            agent,
            redacted,
            parts: before.metadata.parts.split(","),
          };
        }

        const replyTo = send
          ? input.replyTo
          : await replyId(db, { member, link: current }, input);
        const pinned = send ? input.agentId : await stagedAgent(db, input);
        const agent = replyTo
          ? await replyAgent(db, current, agents, replyTo)
          : pinned
            ? agents.find((one) => one.id === pinned)
            : answering(agents, current.agentId);
        if (!agent) {
          if (replyTo || pinned) throw unknown();
          throw new LineError("no_agent", "None of your agents listens yet.");
        }
        if (pinned && agent.id !== pinned) throw unknown();
        await available(db, member.id, agent.id);
        if (!send) return { agentId: agent.id, ...(replyTo && { replyTo }) };

        const { id } = await store(ctx, member, agent.id, fromTelegram, {
          excerpt: await selectedExcerpt(ctx, current, agent.id, input),
          text: await notice(db, member.id),
          ref,
          link: linkId,
          parts: parts.join(","),
          thread: input.thread,
          model: input.model,
          effort: input.effort,
          replyTo,
        });
        const { redacted } = await bindLineFiles(
          ctx,
          {
            memberId: member.id,
            agentId: agent.id,
            direction: "in",
            linkId,
            ref,
            messageId: id,
          },
          input.items,
        );
        return { id, agent, redacted, parts, online: true };
      },
      unknown,
    );
    if ("agentId" in result) return result;
    const receipt = lineReceipt(
      ctx,
      member.id,
      result.agent,
      result.id,
      result.redacted,
      result.online,
    );
    return { ...receipt, parts: result.parts };
  });
}

export async function answerLineFile(
  ctx: LineContext,
  listener: Listener,
  input: Answer & Upload & { set?: LineFileSet },
): Promise<{ id: string; linked: true }> {
  if (
    (input.set !== undefined && !fileSet.safeParse(input.set).success) ||
    input.ref !== fileAnswerRef(input.replyTo, input.set)
  )
    throw unknown();
  return answer(ctx, listener, input);
}

export async function answerLineText(
  ctx: LineContext,
  listener: Listener,
  input: Answer & TextAnswer,
): Promise<{ id: string; linked: true; at?: string }> {
  const prefix = `${input.replyTo}.`;
  if (
    !input.ref.startsWith(prefix) ||
    !/^[1-9]\d*$/.test(input.ref.slice(prefix.length)) ||
    input.ref.length > 64
  )
    throw unknown();
  return answer(ctx, listener, input);
}

// Even a text refusal belongs to one Telegram turn and one live pair.
async function answer(
  ctx: LineContext,
  { agent, person }: Listener,
  input: Answer & ((Upload & { set?: LineFileSet }) | TextAnswer),
) {
  const { ref, linkId, replyTo } = input;
  const link = { id: linkId, actorId: person.id };
  return inTurn(agent.id, () =>
    whileLinked(
      ctx,
      link,
      async (ctx) => {
        const pair = await ctx.db
          .select()
          .from(actor)
          .where(
            and(
              inArray(actor.id, [agent.id, person.id]),
              isNull(actor.disabledAt),
              isNull(actor.removedAt),
            ),
          )
          .for("share");
        const sender = pair.find(
          (one) =>
            one.id === agent.id &&
            one.kind === "agent" &&
            one.ownerId === person.id,
        );
        if (
          !sender ||
          !pair.some((one) => one.id === person.id && one.kind === "human")
        )
          throw unknown();
        const parent = await messageById(ctx.db, replyTo);
        if (
          parent?.senderId !== person.id ||
          parent.recipientId !== agent.id ||
          parent.channel !== dmChannel(person.id, agent.id) ||
          parent.metadata.via !== fromTelegram ||
          parent.metadata.link !== linkId
        )
          throw unknown();

        const file = "data" in input;
        const before = await repeated(
          ctx,
          agent.id,
          { via: fromListener, link: linkId, ref },
          person.id,
          file || !!input.question || !!input.private,
        );
        // The link lock serializes the size check and the new receipt.
        // Keep the total valid even after earlier bytes have expired.
        if (file) {
          const previous = await ctx.db
            .select({ metadata: message.metadata })
            .from(message)
            .where(
              and(
                eq(message.senderId, agent.id),
                eq(message.recipientId, person.id),
                eq(message.replyToId, replyTo),
                sql`${message.metadata} @> ${JSON.stringify({ via: fromListener, link: linkId, files: "1" })}::text::jsonb`,
              ),
            );
          let total = before ? 0 : input.data.length;
          for (const { metadata } of previous) {
            const saved = metadata._line && JSON.parse(metadata._line);
            if (saved?.set?.of !== input.set?.of) throw unknown();
            total += saved?.size ?? 0;
          }
          if (total > maxLineSetSize) throw new LineFileError("file_size");
        }
        if (before) {
          if (
            before.replyToId !== replyTo ||
            before.channel !== parent.channel ||
            file !== (before.metadata.files === "1")
          )
            throw unknown();
          return {
            id: before.id,
            linked: true as const,
            ...(!file && input.question && { at: before.createdAt }),
          };
        }
        const scope = {
          memberId: person.id,
          agentId: agent.id,
          direction: "out" as const,
          linkId,
          ref,
        };
        let staged: { id: string } | undefined;
        if (file) {
          requireFilePeer("bot");
          const { name, mime, kind, data } = input;
          staged = await stageLineFile(ctx, {
            ...scope,
            part: "1",
            name,
            mime,
            kind,
            data,
          });
        }
        const { id, createdAt } = await store(
          ctx,
          sender,
          person.id,
          fromListener,
          {
            silent: true,
            text: file ? await notice(ctx.db, person.id) : input.text,
            link: linkId,
            ref,
            replyTo,
            parts: file ? "1" : undefined,
            ...(file &&
              input.set && { set: input.set, size: input.data.length }),
            ...(!file &&
              input.private && {
                placeholder: t(
                  await languageOfActor(ctx.db, person.id),
                  "line.telegramReply",
                ),
              }),
            used: input.used,
            question: file ? undefined : input.question,
            format: file ? undefined : input.format,
            resume: file ? undefined : input.resume,
          },
        );
        if (staged)
          await bindLineFiles(ctx, { ...scope, messageId: id }, [
            { id: staged.id, part: "1", caption: "", forwarded: false },
          ]);
        return {
          id,
          linked: true as const,
          ...(!file && input.question && { at: createdAt }),
        };
      },
      unknown,
    ),
  );
}
