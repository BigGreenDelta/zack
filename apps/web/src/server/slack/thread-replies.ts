import {
  callOp,
  type Db,
  deferredTransaction,
  languageOfActor,
  normalizeOpError,
  recordRequestFollowUp,
  schema,
  workspaceLanguage,
} from "@zack/core";
import { t } from "@zack/i18n";
import { and, eq, like, sql } from "drizzle-orm";
import { withCardLock } from "./actions";
import { context } from "./blocks";
import { SlackApiError, slackClient } from "./client";
import type { SlackConfig } from "./config";
import type { Job, Runtime, TurnPayload } from "./conversation";
import { recordSlackReply } from "./health";
import { createUserLookup } from "./identity";
import { once, postOnce, requireSlackDelivery } from "./outbox";

const notificationKey =
  /^notify:(?:reroute:)?([a-f0-9-]{36})(?::(request-rerouted:[a-f0-9-]+))?$/i;

type ThreadCard = { itemId: string; revision?: string; decision: boolean };

/** Bind the reply to a delivery Zack recorded, using Slack's channel and root ts. */
export async function notificationThread(
  db: Db,
  channel: string,
  root: string,
): Promise<ThreadCard | undefined> {
  const post = schema.slackPost;
  const [delivery] = await db
    .select({ key: post.key, state: schema.slackJob.state })
    .from(post)
    .innerJoin(schema.slackJob, eq(schema.slackJob.id, post.key))
    .where(
      and(
        eq(post.channel, channel),
        eq(post.ts, root),
        like(post.key, "notify:%"),
      ),
    );
  const match = delivery?.key.match(notificationKey);
  if (!match) return;
  const item = await db.query.inboxItem.findFirst({
    where: eq(schema.inboxItem.id, match[1]),
    columns: { kind: true, requestId: true },
  });
  const decision =
    delivery.state?.threadDecision === true ||
    (!!item && (!!item.requestId || item.kind !== "mention"));
  return {
    itemId: match[1],
    revision:
      match[2] ??
      (delivery.key.startsWith("notify:reroute:")
        ? "request-rerouted"
        : undefined),
    decision,
  };
}

const normalize = (text: string) =>
  text.trim().replace(/\s+/gu, " ").toLowerCase();

function chosenOption(text: string, options: string[]) {
  const exact = options.find((option) => option === text);
  if (exact) return exact;
  const matches = options.filter(
    (option) => normalize(option) === normalize(text),
  );
  if (matches.length === 1) return matches[0];
  const index = /^(?:option\s+|antwort\s+)?([1-4])[.)]?$/iu.exec(text)?.[1];
  return index ? options[Number(index) - 1] : undefined;
}

function replyText(payload: TurnPayload) {
  const text = payload.botUser
    ? payload.text.replaceAll(`<@${payload.botUser}>`, "")
    : payload.text;
  return text
    .replace(/&(lt|gt|amp);/g, (_match, entity: string) =>
      entity === "lt" ? "<" : entity === "gt" ? ">" : "&",
    )
    .trim();
}

type Receipt =
  | "slackThread.sent"
  | "slackThread.followUp"
  | "slackThread.answered"
  | "slackThread.closed"
  | "slackThread.expired"
  | "slackThread.recipient"
  | "slackThread.buttons"
  | "slackThread.inbox"
  | "slackThread.approval"
  | "slackThread.terminal"
  | "slackThread.clarify"
  | "slackThread.invalid";

const terminal = new Set<Receipt>([
  "slackThread.sent",
  "slackThread.answered",
  "slackThread.closed",
  "slackThread.expired",
]);

export async function handleThreadReply(
  runtime: Runtime,
  config: SlackConfig,
  job: Job,
  payload: TurnPayload,
  card: ThreadCard,
) {
  const { db } = runtime;
  await requireSlackDelivery(db);
  const client = slackClient(config);
  const { actor } = await createUserLookup(
    db,
    client,
    config,
    payload.team,
  )(payload.user);
  const language = actor
    ? await languageOfActor(db, actor)
    : (await workspaceLanguage(db)) === "de"
      ? "de"
      : "en";
  const text = replyText(payload);

  // The domain write lock also serializes Inbox and button answers. Store the
  // result with the answer so a retry can finish delivery without answering again.
  const receipt =
    (job.state?.threadReceipt as Receipt | undefined) ??
    (await deferredTransaction(db, async (tx, deferred) => {
      const result = await (async (): Promise<Receipt> => {
        await requireSlackDelivery(tx);
        const item = await tx.query.inboxItem.findFirst({
          where: eq(schema.inboxItem.id, card.itemId),
        });
        if (!item) return "slackThread.closed";
        if (!actor || item.actorId !== actor.id) return "slackThread.recipient";
        const current = await tx.query.actor.findFirst({
          where: eq(schema.actor.id, actor.id),
        });
        if (!current || current.disabledAt) return "slackThread.recipient";
        if (
          !item.clearedAt &&
          (card.revision || item.action?.startsWith("request-rerouted")) &&
          card.revision !== item.action
        )
          return "slackThread.closed";
        const ctx = {
          ...runtime,
          db: tx,
          deferred,
          actor: current,
          via: "slack" as const,
          now: new Date(),
        };
        try {
          if (item.requestId) {
            const row = await tx.query.request.findFirst({
              where: eq(schema.request.id, item.requestId),
            });
            if (
              !row ||
              row.stoppedAt ||
              row.closedAt ||
              row.question.withdrawal ||
              (row.handoff?.returnedAt && !row.targetId)
            )
              return "slackThread.closed";
            if (row.answeredAt) return "slackThread.answered";
            const late =
              !!row.fallbackAt || Date.parse(row.deadline) <= +ctx.now;
            // Ordinary answers can still be recorded after fallback, like in
            // the Inbox. Timed approvals, handoffs and live prompts cannot.
            if (
              late &&
              (row.approval ||
                (row.handoff &&
                  (row.targetId ||
                    row.handoff.slot ||
                    row.handoff.form === "credential")) ||
                row.prompt?.interactive ||
                row.recoveryRunId)
            )
              return "slackThread.expired";
            if (item.clearedAt) return "slackThread.closed";
            if (row.approval) return "slackThread.approval";
            if (row.handoff?.form === "credential" || row.handoff?.slot)
              return "slackThread.inbox";
            if (
              row.handoff &&
              row.targetId &&
              !(
                row.targetId === actor.id &&
                row.reviewerId === actor.id &&
                row.decision === "once" &&
                row.handoff.recoveredRunId
              )
            )
              return "slackThread.buttons";
            if (row.prompt && !row.prompt.interactive)
              return "slackThread.terminal";
            if (row.action || row.recoveryRunId) return "slackThread.buttons";
            if (row.clarify) {
              const lines = text.split(/\r?\n/u);
              const selections = row.clarify.map((question, index) =>
                chosenOption(lines[index] ?? "", question.options),
              );
              if (
                lines.length === selections.length &&
                selections.every((option) => option !== undefined)
              ) {
                await callOp(ctx, "request.answer", { id: row.id, selections });
                return "slackThread.sent";
              }
              if (!text.endsWith("?")) return "slackThread.clarify";
            }
            const option = row.clarify
              ? undefined
              : chosenOption(text, row.question.options);
            if (
              !option &&
              text.endsWith("?") &&
              !row.prompt &&
              row.ownerId === actor.id
            ) {
              if (late) return "slackThread.expired";
              await recordRequestFollowUp(ctx, row.id, text);
              return "slackThread.followUp";
            }
            if (row.question.multiple) {
              if (!option) return "slackThread.buttons";
              await callOp(ctx, "request.answer", {
                id: row.id,
                selections: [option],
              });
            } else {
              await callOp(ctx, "request.answer", {
                id: row.id,
                reply: option ?? text,
              });
            }
            return "slackThread.sent";
          }
          if (item.kind === "answer" && item.taskId) {
            const task = await tx.query.task.findFirst({
              where: eq(schema.task.id, item.taskId),
            });
            if (!task || task.status === "trash") return "slackThread.closed";
            if (task.answer) return "slackThread.answered";
            if (item.clearedAt) return "slackThread.closed";
            const option = chosenOption(text, task.options ?? []);
            if (!option) return "slackThread.buttons";
            await callOp(ctx, "task.answer", {
              id: task.num,
              ...(task.multiple
                ? { selections: [option] }
                : { answer: option }),
            });
            return "slackThread.sent";
          }
          return item.clearedAt ? "slackThread.closed" : "slackThread.buttons";
        } catch (error) {
          const failure = normalizeOpError(error);
          if (failure.code === "internal") throw error;
          if (failure.code === "area_disabled") return "slackThread.inbox";
          if (failure.code === "validation") return "slackThread.invalid";
          if (failure.code === "forbidden") return "slackThread.recipient";
          return "slackThread.closed";
        }
      })();
      await tx
        .update(schema.slackJob)
        .set({
          state: sql`coalesce(${schema.slackJob.state}, '{}'::jsonb) || ${JSON.stringify({ threadReceipt: result })}::jsonb`,
        })
        .where(eq(schema.slackJob.id, job.id));
      return result;
    }));

  const destination = { channel: payload.channel, thread_ts: payload.root };
  const confirmation = { ...destination, text: t(language, receipt) };
  if (receipt === "slackThread.recipient") {
    await once(db, `thread-reply:${job.id}`, payload.channel, () =>
      client.ephemeral({ ...confirmation, user: payload.user }),
    );
  } else {
    await postOnce(db, client, `thread-reply:${job.id}`, confirmation);
    if (terminal.has(receipt)) {
      // A click and a reply share the same card lock. Fetch the latest blocks
      // while holding it so an older click's payload cannot restore controls.
      await withCardLock(db, payload.channel, payload.root, async () => {
        const original = await client.rootMessage(
          payload.channel,
          payload.root,
        );
        if (!original?.blocks) return;
        const line = t(
          language,
          receipt === "slackThread.sent" ? "slackThread.answered" : receipt,
        );
        await client
          .update({
            channel: payload.channel,
            ts: payload.root,
            text: original.text ?? line,
            blocks: [
              ...original.blocks.filter(
                (block) =>
                  block.type !== "actions" &&
                  block.block_id !== "zack:thread-help" &&
                  block.block_id !== "zack:thread-outcome",
              ),
              { ...context(line), block_id: "zack:thread-outcome" },
            ],
          })
          .catch((error: unknown) => {
            if (
              !(
                error instanceof SlackApiError &&
                error.code === "message_not_found"
              )
            )
              throw error;
          });
      });
    }
  }
  await recordSlackReply(db, job);
  return true;
}
