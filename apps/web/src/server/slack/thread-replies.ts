import {
  type Actor,
  callOp,
  type Db,
  deferredTransaction,
  isAreaOn,
  languageOfActor,
  normalizeOpError,
  recordRequestFollowUp,
  requestArea,
  requestText,
  schema,
  workspaceLanguage,
} from "@zack/core";
import { type AgentModel, classifyRequestReply } from "@zack/core/agent";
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

type ThreadCard = { itemId: string; revision?: string };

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
    columns: { requestId: true, kind: true },
  });
  if (
    !item?.requestId &&
    item?.kind !== "approval" &&
    delivery.state?.replyCard !== true
  )
    return;
  return {
    itemId: match[1],
    revision:
      match[2] ??
      (delivery.key.startsWith("notify:reroute:")
        ? "request-rerouted"
        : undefined),
  };
}

function replyText(payload: TurnPayload) {
  return payload.text.replace(/&(lt|gt|amp);/g, (_match, entity: string) =>
    entity === "lt" ? "<" : entity === "gt" ? ">" : "&",
  );
}

type Receipt =
  | "slackThread.sent"
  | "slackThread.sentLate"
  | "slackThread.followUp"
  | "slackThread.followUpLate"
  | "slackThread.answered"
  | "slackThread.closed"
  | "slackThread.expired"
  | "slackThread.recipient"
  | "slackThread.buttons"
  | "slackThread.inbox"
  | "slackThread.approval"
  | "slackThread.terminal"
  | "slackThread.invalid";

const terminal = new Set<Receipt>([
  "slackThread.sent",
  "slackThread.sentLate",
  "slackThread.answered",
  "slackThread.closed",
  "slackThread.expired",
]);

type Request = typeof schema.request.$inferSelect;
type InboxItem = typeof schema.inboxItem.$inferSelect;

function closedCard(item: InboxItem, card: ThreadCard) {
  return (
    !item.clearedAt &&
    (card.revision || item.action?.startsWith("request-rerouted")) &&
    card.revision !== item.action
  );
}

function requestReplyState(
  row: Request | undefined,
  item: InboxItem,
  actor: Actor,
  now: Date,
): { receipt: Receipt } | { row: Request; late: boolean } {
  if (
    !row ||
    row.stoppedAt ||
    row.closedAt ||
    row.question.withdrawal ||
    (row.handoff?.returnedAt && !row.targetId)
  )
    return { receipt: "slackThread.closed" };
  if (row.answeredAt) return { receipt: "slackThread.answered" };
  const late = !!row.fallbackAt || Date.parse(row.deadline) <= +now;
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
    return { receipt: "slackThread.expired" };
  if (item.clearedAt) return { receipt: "slackThread.closed" };
  if (row.approval) return { receipt: "slackThread.approval" };
  if (row.handoff?.form === "credential" || row.handoff?.slot)
    return { receipt: "slackThread.inbox" };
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
    return { receipt: "slackThread.buttons" };
  if (row.prompt && !row.prompt.interactive)
    return { receipt: "slackThread.terminal" };
  if (row.action || row.recoveryRunId)
    return { receipt: "slackThread.buttons" };
  return { row, late };
}

export async function handleThreadReply(
  runtime: Runtime,
  config: SlackConfig,
  job: Job,
  payload: TurnPayload,
  card: ThreadCard,
  model: AgentModel | undefined,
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
  const stored = job.state?.threadReceipt as Receipt | undefined;
  async function classify() {
    if (stored || !actor || !text.trim()) return;
    const item = await db.query.inboxItem.findFirst({
      where: eq(schema.inboxItem.id, card.itemId),
    });
    if (!item?.requestId || item.actorId !== actor.id || closedCard(item, card))
      return;
    const row = await db.query.request.findFirst({
      where: eq(schema.request.id, item.requestId),
    });
    if ("receipt" in requestReplyState(row, item, actor, new Date()) || !row)
      return;
    try {
      requestText(text);
    } catch {
      return;
    }
    const area = requestArea(row);
    if (area && !(await isAreaOn(db, area))) return;
    const { question, options, recommended } = row.question;
    return {
      id: row.id,
      decision: await classifyRequestReply(model, {
        question,
        options,
        recommended,
        clarifications: row.clarify,
        reply: text,
      }),
    };
  }
  const classified = await classify();

  // Classification cannot hold the domain write lock. Validate the current
  // card again under that lock and persist the result alongside the answer.
  const receipt =
    stored ??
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
        if (closedCard(item, card)) return "slackThread.closed";
        if (!item.requestId)
          return item.kind === "approval" && !item.clearedAt
            ? "slackThread.buttons"
            : "slackThread.closed";
        const ctx = {
          ...runtime,
          db: tx,
          deferred,
          actor: current,
          via: "slack" as const,
          now: new Date(),
        };
        const row = await tx.query.request.findFirst({
          where: eq(schema.request.id, item.requestId),
        });
        const state = requestReplyState(row, item, current, ctx.now);
        if ("receipt" in state) return state.receipt;
        const { row: request, late } = state;
        try {
          requestText(text);
          const decision =
            classified?.id === request.id ? classified.decision : undefined;
          if (decision?.kind === "answer" && text.trim()) {
            const picks = decision.selections;
            const valid = request.clarify
              ? picks.length === request.clarify.length &&
                request.clarify.every((question, index) =>
                  question.options.includes(picks[index]),
                )
              : new Set(picks).size === picks.length &&
                picks.every((pick) =>
                  request.question.options.includes(pick),
                ) &&
                (request.question.multiple
                  ? picks.length > 0
                  : picks.length <= 1);
            if (valid) {
              try {
                await callOp(
                  { ...ctx, slackAnswerText: text },
                  "request.answer",
                  {
                    id: request.id,
                    ...(request.clarify || request.question.multiple
                      ? { selections: picks }
                      : picks[0]
                        ? { reply: picks[0] }
                        : {}),
                  },
                );
                return late ? "slackThread.sentLate" : "slackThread.sent";
              } catch (error) {
                if (normalizeOpError(error).code !== "validation") throw error;
              }
            }
          }
          // Unrelated comments and an uncertain or unavailable classifier
          // still deliver the verified person's exact words to the asker.
          await recordRequestFollowUp(ctx, request.id, text);
          return late ? "slackThread.followUpLate" : "slackThread.followUp";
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
          receipt === "slackThread.sent" || receipt === "slackThread.sentLate"
            ? "slackThread.answered"
            : receipt,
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
