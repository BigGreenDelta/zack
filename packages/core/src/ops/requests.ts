import { randomUUID } from "node:crypto";
import {
  and,
  asc,
  desc,
  eq,
  gt,
  inArray,
  isNotNull,
  isNull,
  lte,
  ne,
  or,
  type SQLWrapper,
  sql,
} from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { z } from "zod";
import { areaDisabled, isAreaOn, readAreas } from "../areas.ts";
import { writeTransaction } from "../db/index.ts";
import {
  requestArea,
  requireRecordChange,
  visibleRequest,
} from "../db/record-areas.ts";
import {
  actor,
  agentRun,
  apiToken,
  inboxItem,
  request,
  task,
} from "../db/schema.ts";
import { conflict, forbidden, found, validation } from "../errors.ts";
import { Audit } from "../events.ts";
import { configuredPush, sendPush } from "../push.ts";
import { approvalPayload, freezeApproval } from "./approval-action.ts";
import type { OpContext, RunContext } from "./define.ts";
import { defineOp } from "./define.ts";
import {
  actorRef,
  datetime,
  getTask,
  options,
  recordId,
  slug,
  taskRef,
} from "./fields.ts";
import { applyKeyReview } from "./key-reviews.ts";

import {
  assertRequestTaskAvailable,
  assertRequestTaskVisible,
  canSeeRequestTask,
  releasedRequestDecisions,
  requestParticipant,
  requestTaskAvailable,
  requestTaskVisibility,
} from "./request-access.ts";
import {
  autonomyPreset,
  effectiveActionMode,
  ownerPreset,
  setActionPolicy,
} from "./request-policy.ts";
import {
  assertPrivateCredentialInput,
  credentialValue,
  revokeSecret,
  sealCredential,
} from "./request-secrets.ts";
import { requestSlot } from "./request-slots.ts";
import { requestLine as line, requestText } from "./request-text.ts";

type Request = typeof request.$inferSelect;

const questionFields = {
  activity: line(160, "Plain German."),
  blocker: line(160),
  question: line(160),
  options,
  recommended: line(120, "Exact option label."),
  reason: line(160),
  fallback: line(160, "Action at the deadline."),
};

function state(row: Request, now: Date) {
  if (row.answeredAt) return "answered";
  if (row.fallbackAt || Date.parse(row.deadline) <= +now) return "fallback";
  return "pending";
}

const presentation = (row: Request, now: Date) => ({
  ...row,
  credentialRef:
    row.secretRef && !row.stoppedAt ? `secret://${row.secretRef}` : null,
  state: state(row, now),
});

async function requestById(ctx: OpContext, id: string, actionable = false) {
  const [row] = await ctx.db
    .select()
    .from(request)
    .where(and(eq(request.id, id), requestTaskVisibility(ctx, request.taskId)));
  const result = found(row, "Request");
  const area = requestArea(result);
  if (area && !(await isAreaOn(ctx.db, area))) throw areaDisabled(area);
  if (actionable) {
    if (result.stoppedAt) conflict("This handoff was stopped.");
    if (result.closedAt)
      conflict("This request was closed when its task was trashed.");
    await assertRequestTaskAvailable(ctx, result.taskId);
  }
  return result;
}

async function insertRequest(
  ctx: RunContext,
  input: typeof request.$inferInsert,
) {
  await assertRequestTaskAvailable(ctx, input.taskId ?? null);
  const [run] = input.taskId
    ? await ctx.db
        .select({ id: agentRun.id })
        .from(agentRun)
        .where(
          and(
            eq(agentRun.taskId, input.taskId),
            eq(agentRun.agentId, ctx.actor.id),
            eq(agentRun.state, "running"),
          ),
        )
        .limit(1)
    : [];
  return ctx.audit.insert("request", { ...input, runId: run?.id ?? null });
}

export async function notifyOwner(
  ctx: RunContext,
  row: Request,
  rerouted = false,
) {
  const recipientId = row.reviewerId ?? row.ownerId;
  const [recipient] = await ctx.db
    .select()
    .from(actor)
    .where(eq(actor.id, recipientId));
  if (!recipient || recipient.disabledAt)
    forbidden("This request has no active human recipient.");
  await assertRequestTaskVisible({ ...ctx, actor: recipient }, row.taskId);
  const [existing] = rerouted
    ? await ctx.db
        .select()
        .from(inboxItem)
        .where(eq(inboxItem.requestId, row.id))
    : [];
  const delivery = existing
    ? await ctx.audit.update("inbox_item", existing, {
        actorId: recipientId,
        clearedAt: null,
        action: `request-rerouted:${randomUUID()}`,
        createdAt: ctx.now.toISOString(),
      })
    : await ctx.audit.insert("inbox_item", {
        kind: "request",
        actorId: recipientId,
        taskId: row.taskId,
        requestId: row.id,
        title: row.question.question,
      });
  const push = ctx.push ?? configuredPush;
  if (push)
    ctx.afterCommit.push(async (db) => {
      const area = requestArea(row);
      if (area && !(await isAreaOn(db, area))) return;
      const current = await db.query.inboxItem.findFirst({
        where: and(eq(inboxItem.id, delivery.id), isNull(inboxItem.clearedAt)),
      });
      if (
        !current ||
        current.actorId !== recipientId ||
        current.action !== delivery.action
      )
        return;
      await sendPush(db, push, recipientId, {
        title: row.approval
          ? "Freigabe erforderlich"
          : row.action
            ? "Kurz übernehmen"
            : row.clarify
              ? "Auftrag klären"
              : row.handoff
                ? "Übergabe prüfen"
                : row.prompt
                  ? "Sitzung wartet auf dich"
                  : "Frage an dich",
        body: row.question.question,
        path: `/inbox?r=${row.id}`,
        tag: delivery.action
          ? `zack-request-${row.id}-${delivery.action}`
          : `zack-request-${row.id}`,
      });
    });
}

async function requestOwner(ctx: OpContext) {
  if (ctx.actor.kind !== "agent" || !ctx.actor.ownerId)
    forbidden("Sign in as an agent with a human owner.");
  const [owner] = await ctx.db
    .select()
    .from(actor)
    .where(
      and(
        eq(actor.id, ctx.actor.ownerId),
        eq(actor.kind, "human"),
        isNull(actor.disabledAt),
      ),
    );
  if (!owner) forbidden("This agent needs an active human owner.");
  return owner;
}

export async function limitRequests(ctx: OpContext) {
  const recent = await ctx.db
    .select({ id: request.id })
    .from(request)
    .where(
      and(
        eq(request.requesterId, ctx.actor.id),
        sql`coalesce(${request.approval}->'review'->>'stage','') <> 'owner'`,
        gt(request.createdAt, new Date(+ctx.now - 3_600_000).toISOString()),
      ),
    )
    .limit(6);
  if (recent.length >= 6)
    conflict(
      "You have sent six requests in the last hour. Decide reversible details yourself or bundle related questions.",
    );
}

const ask = defineOp({
  name: "request.ask",
  kind: "write",
  summary: "One German question.",
  input: z.strictObject({
    ...questionFields,
    deadline: datetime,
    riskyFallback: z
      .boolean()
      .optional()
      .describe("One reminder for a risky fallback."),
    task: taskRef.optional(),
  }),
  async handler(ctx, { deadline, task, riskyFallback, ...question }) {
    const owner = await requestOwner(ctx);
    if (!question.options.includes(question.recommended))
      validation(
        "Set recommended to one exact value from options and explain it in reason.",
      );
    const due = deadlineFor(ctx, deadline);
    for (const value of Object.values(question).flat()) requestText(value);
    const taskId = task === undefined ? null : (await getTask(ctx, task)).id;
    await assertRequestTaskVisible(ctx, taskId);
    await limitRequests(ctx);
    const row = await insertRequest(ctx, {
      ownerId: owner.id,
      requesterId: ctx.actor.id,
      taskId,
      question,
      riskyFallback,
      deadline: due,
    });
    await notifyOwner(ctx, row);
    return presentation(row, ctx.now);
  },
});

const reportPrompt = defineOp({
  name: "request.prompt",
  kind: "write",
  summary: "Installed hooks only.",
  input: z.strictObject({
    harness: z.enum(["claude", "codex", "gemini"]),
    machine: line(120),
    cwd: line(240),
    session: line(120),
    key: z.string().regex(/^[a-f0-9]{64}$/),
    label: line(
      160,
      "Safe prompt label. Omit command text and tool arguments.",
    ),
    choices: options.optional().describe("Claude single-select only."),
  }),
  async handler(ctx, { key, label, choices, ...location }) {
    const owner = await requestOwner(ctx);
    const [existing] = await ctx.db
      .select()
      .from(request)
      .where(
        and(eq(request.requesterId, ctx.actor.id), eq(request.promptKey, key)),
      );
    if (existing) return presentation(existing, ctx.now);
    if (choices && location.harness !== "claude")
      validation("Only Claude questions accept remote answers.");
    for (const value of [label, ...(choices ?? []), ...Object.values(location)])
      requestText(value);
    await limitRequests(ctx);
    const row = await insertRequest(ctx, {
      ownerId: owner.id,
      requesterId: ctx.actor.id,
      promptKey: key,
      prompt: { ...location, interactive: !!choices },
      deadline: new Date(
        +ctx.now + (choices ? 30_000 : 3_600_000),
      ).toISOString(),
      question: {
        activity: "Eine Sitzung wartet auf deine Eingabe.",
        blocker: `${location.harness} · ${location.machine}`,
        question: label,
        options: choices ?? [],
        recommended: "",
        reason: "",
        fallback: "Bitte antworte im Terminal.",
      },
    });
    await notifyOwner(ctx, row);
    return presentation(row, ctx.now);
  },
});

const requestCursor = alias(request, "request_cursor");

function claimableNeeds(ctx: OpContext) {
  const agent = ctx.actor;
  const tags = agent.capabilityProfile?.tags ?? [];
  if (agent.kind !== "agent" || !agent.ownerId) return sql`false`;
  return and(
    isNotNull(request.handoff),
    or(
      and(
        eq(request.ownerId, agent.ownerId),
        sql`${request.handoff}->>'target' is null`,
      ),
      sql`${request.handoff}->>'target' = ${agent.handle}`,
    ),
    ne(request.requesterId, agent.id),
    isNull(request.targetId),
    isNull(request.routedAt),
    isNull(request.answeredAt),
    isNull(request.stoppedAt),
    gt(request.deadline, ctx.now.toISOString()),
    recentlyConnected(ctx, sql`${agent.id}::uuid`),
    requestTaskAvailable(request.taskId),
    or(
      inArray(sql`${request.handoff}->>'capability'`, tags),
      sql`${request.handoff}->>'capability' is null`,
    ),
  );
}

const pendingCrossOwnerTitle = "Wartet auf Freigabe deiner Ansprechperson.";

function availablePresentation(row: Request, ctx: OpContext) {
  if (row.ownerId === ctx.actor.ownerId) return presentation(row, ctx.now);
  return presentation(
    {
      ...row,
      taskId: null,
      runId: null,
      handoff: row.handoff && {
        ...row.handoff,
        evidenceNeeded: "",
        slot: undefined,
      },
      question: {
        question: pendingCrossOwnerTitle,
        activity: "",
        blocker: "",
        options: [],
        recommended: "",
        reason: "",
        fallback: "",
      },
    },
    ctx.now,
  );
}

const list = defineOp({
  name: "request.list",
  kind: "read",
  summary: "Browse requests.",
  input: z.strictObject({
    id: recordId.optional(),
    task: taskRef.optional(),
    open: z.boolean().optional(),
    handoffs: z.boolean().optional(),
    available: z.boolean().optional().describe("Needs you can claim."),
    before: recordId
      .optional()
      .describe("Cursor returned by the previous page."),
    limit: z.number().int().min(1).max(50).optional(),
  }),
  async handler(ctx, input) {
    const areas = await readAreas(ctx.db);
    const taskId =
      input.task === undefined
        ? undefined
        : (await getTask(ctx, input.task)).id;
    const limit = input.limit ?? 25;
    const target = ctx.db
      .$with("request_target")
      .as(ctx.db.select({ id: actor.id, handle: actor.handle }).from(actor));
    const rows = await ctx.db
      .with(target)
      .select({
        row: request,
        to: target.handle,
        from: actor.handle,
        task: task.num,
      })
      .from(request)
      .innerJoin(actor, eq(actor.id, request.requesterId))
      .leftJoin(task, eq(task.id, request.taskId))
      .leftJoin(target, eq(target.id, request.targetId))
      .where(
        and(
          input.available ? claimableNeeds(ctx) : requestParticipant(ctx),
          requestTaskVisibility(ctx, request.taskId),
          input.handoffs ? isNotNull(request.handoff) : undefined,
          visibleRequest(areas),
          input.id ? eq(request.id, input.id) : undefined,
          taskId ? eq(request.taskId, taskId) : undefined,
          input.open
            ? and(
                isNull(request.answeredAt),
                requestTaskAvailable(request.taskId),
                or(
                  gt(request.deadline, ctx.now.toISOString()),
                  and(
                    isNull(request.approval),
                    isNull(request.prompt),
                    isNull(request.targetId),
                  ),
                ),
              )
            : undefined,
          input.before
            ? sql`(${request.createdAt}, ${request.id}) < (${ctx.db
                .select({
                  createdAt: requestCursor.createdAt,
                  id: requestCursor.id,
                })
                .from(requestCursor)
                .where(eq(requestCursor.id, input.before))})`
            : undefined,
        ),
      )
      .orderBy(desc(request.createdAt), desc(request.id))
      .limit(limit + 1);
    return {
      requests: rows.slice(0, limit).map(({ row, from, to, task }) => ({
        ...(input.available
          ? availablePresentation(row, ctx)
          : presentation(row, ctx.now)),
        from,
        to,
        task:
          input.available && row.ownerId !== ctx.actor.ownerId ? null : task,
      })),
      before: rows.length > limit ? rows[limit - 1].row.id : null,
    };
  },
});

async function clearInbox(ctx: RunContext, id: string, irreversible = false) {
  const [item] = await ctx.db
    .select()
    .from(inboxItem)
    .where(eq(inboxItem.requestId, id));
  if (item && !item.clearedAt)
    await ctx.audit.update(
      "inbox_item",
      item,
      {
        clearedAt: ctx.now.toISOString(),
        action: "answered",
      },
      irreversible,
    );
}

export async function closeTaskRequests(ctx: RunContext, taskId: string) {
  const active = await ctx.db
    .select()
    .from(request)
    .where(
      and(
        eq(request.taskId, taskId),
        isNull(request.closedAt),
        or(
          isNull(request.answeredAt),
          and(eq(request.verdict, "yes"), isNull(request.consumedAt)),
        ),
      ),
    );
  const areas = await readAreas(ctx.db);
  for (const row of active)
    await requireRecordChange(ctx.db, async () => areas, "request", row, row);
  const now = ctx.now.toISOString();
  for (const row of active) {
    await ctx.audit.update(
      "request",
      row,
      {
        closedAt: now,
        answeredAt: row.answeredAt ?? now,
        answer: row.answeredAt
          ? row.answer
          : "Die Aufgabe wurde in den Papierkorb gelegt.",
      },
      true,
    );
    await clearInbox(ctx, row.id, true);
  }
}

const answer = defineOp({
  name: "request.answer",
  kind: "write",
  summary: "Reply to a request.",
  positional: ["id", "reply"],
  input: z.strictObject({
    id: recordId,
    reply: line(240, "One option or short free text.").optional(),
    credential: credentialValue.optional(),
    verdict: z.enum(["yes", "change", "no"]).optional(),
    approvedKeys: z
      .array(line(80))
      .max(64)
      .optional()
      .describe(
        "Exact subset of the key review to release. Defaults to all displayed keys on yes.",
      ),
    selections: z
      .array(line(120, "One exact option per clarification in order."))
      .min(1)
      .max(3)
      .optional(),
  }),
  async handler(
    ctx,
    { id, reply, credential, verdict, selections, approvedKeys },
  ) {
    const row = await requestById(ctx, id, true);
    if (ctx.actor.kind !== "human" || row.ownerId !== ctx.actor.id)
      forbidden("Only the addressed person can answer this question.");
    if (row.handoff && row.targetId)
      conflict("Use request.decide to review an agent handoff.");
    const review = row.approval?.review;
    if (
      approvedKeys &&
      (!review ||
        verdict !== "yes" ||
        approvedKeys.some((k) => !review.keys.includes(k)) ||
        new Set(approvedKeys).size !== approvedKeys.length)
    )
      validation("Choose only keys offered on this card.");
    const keySelection = review
      ? verdict === "yes"
        ? review.keys.filter((k) => !approvedKeys || approvedKeys.includes(k))
        : []
      : undefined;
    if (row.approval) {
      if (row.approval.resource === "ssh" && ctx.actor.role !== "owner")
        forbidden("Only the workspace owner can confirm an SSH fingerprint.");
      if (
        !verdict ||
        credential ||
        selections ||
        (verdict === "change" && !reply)
      )
        validation("Choose yes, no or change. Add a short note for change.");
      if (state(row, ctx.now) === "fallback")
        conflict("This approval expired. Ask for approval again.");
      if (verdict === "yes") {
        if (!row.approval.payload)
          conflict("Ask again with a frozen action payload.");
        const [requester] = await ctx.db
          .select()
          .from(actor)
          .where(eq(actor.id, row.requesterId));
        if (
          !requester ||
          requester.disabledAt ||
          (await effectiveActionMode(
            ctx,
            row.approval.payload.kind,
            requester,
          )) === "never"
        )
          forbidden("This agent’s action policy forbids the step.");
      }
    } else if (verdict) validation("Only a Freigabe takes a verdict.");
    if (row.action && (reply !== "Erledigt" || credential || selections))
      validation("Confirm the action with reply Erledigt.");
    if (row.clarify) {
      if (
        !selections ||
        selections.length !== row.clarify.length ||
        selections.some(
          (value, index) => !row.clarify?.[index].options.includes(value),
        ) ||
        reply ||
        credential
      )
        validation("Choose one exact option per clarification in order.");
    } else if (selections) validation("Only a clarification takes selections.");
    if (!row.approval && !row.clarify && !reply && !credential)
      validation("Provide reply or use the private credential field.");
    if (row.prompt && credential)
      validation("Answer harness prompts in words or in the terminal.");
    if (row.prompt?.interactive && state(row, ctx.now) === "fallback")
      conflict(
        "The hook is no longer waiting. Answer in the original terminal.",
      );
    if (row.prompt && !row.prompt.interactive && reply !== "Gesehen")
      validation(
        "Acknowledge this alert with Gesehen. Answer the prompt in the original terminal.",
      );
    if (row.answeredAt) {
      if (
        !credential &&
        !row.secretRef &&
        row.answer === (reply ?? null) &&
        row.verdict === (verdict ?? null) &&
        JSON.stringify(row.selections) ===
          JSON.stringify(keySelection ?? selections ?? null)
      )
        return presentation(row, ctx.now);
      conflict("This question already has an answer.");
    }
    if (credential && reply?.includes(credential))
      validation("Keep the credential out of the reply text.");
    const text = reply ? requestText(reply) : null;
    if (row.handoff?.slot) {
      if (!credential) validation("This delivery requires a credential.");
      if (state(row, ctx.now) !== "pending")
        conflict("This delivery has expired.");
    }
    const secretRef = credential
      ? await deliverCredential(ctx, row, credential)
      : null;
    const result = await ctx.audit.update("request", row, {
      secretRef,
      verdict,
      selections: keySelection ?? selections,
      fallbackAt: state(row, ctx.now) === "fallback" ? row.deadline : null,
      answer: text,
      answeredAt: ctx.now.toISOString(),
    });
    if (review && keySelection)
      await applyKeyReview(ctx, row, keySelection, text ?? undefined);
    if (row.clarify && selections && row.taskId) {
      const [linked] = await ctx.db
        .select()
        .from(task)
        .where(eq(task.id, row.taskId));
      if (linked) {
        const answered = row.clarify.map((question, index) => ({
          question: question.question,
          answer: selections[index],
          askedBy: row.requesterId,
          answeredBy: ctx.actor.id,
          requestId: row.id,
        }));
        const previous = (linked.clarifications ?? []).filter(
          (entry) => !answered.some((item) => item.question === entry.question),
        );
        await ctx.audit.update("task", linked, {
          clarifications: [...previous, ...answered].slice(-6),
          updatedAt: ctx.now.toISOString(),
        });
        for (const entry of answered)
          await ctx.audit.insert("comment", {
            taskId: linked.id,
            authorId: ctx.actor.id,
            body: `Geklärt · ${entry.question} → ${entry.answer}`,
            kind: "answer",
          });
      }
    }
    await clearInbox(ctx, id);
    return presentation(result, ctx.now);
  },
});

async function persistFallback(ctx: RunContext, row: Request) {
  const settled = await ctx.audit.update("request", row, {
    fallbackAt: row.deadline,
  });
  if (row.prompt || row.approval || row.handoff) await clearInbox(ctx, row.id);
  await ctx.audit.flush("Applied request deadline fallback.");
  return settled;
}

async function settleWaitDeadline(ctx: RunContext, id: string) {
  if (ctx.readonly)
    forbidden("Use a writable connection to settle this request deadline.");
  const { result, events } = await writeTransaction(ctx.db, async (db) => {
    const now = ctx.clock?.() ?? ctx.now;
    const row = await requestById({ ...ctx, db }, id);
    if (row.requesterId !== ctx.actor.id)
      forbidden("Only the requester can wait for this answer.");
    const audit = new Audit(db, {
      actorId: ctx.actor.id,
      via: ctx.via,
      op: "request.wait",
      at: now.toISOString(),
      proposed: false,
    });
    const updated =
      !row.fallbackAt && state(row, now) === "fallback"
        ? await persistFallback({ ...ctx, db, now, audit }, row)
        : row;
    return { result: presentation(updated, now), events: audit.events };
  });
  const publish = () => ctx.bus?.publish(events);
  if (ctx.deferred) ctx.deferred.push(publish);
  else publish();
  return result;
}

const wait = defineOp({
  name: "request.wait",
  kind: "read",
  summary: "Wait up to 12 seconds.",
  positional: ["id"],
  input: z.strictObject({
    id: recordId,
    seconds: z.number().int().min(0).max(12).optional(),
  }),
  async handler(ctx, { id, seconds = 12 }) {
    const end = Date.now() + seconds * 1000;
    let wake: (() => void) | undefined;
    let changed = false;
    const unsubscribe = ctx.bus?.subscribe((event) => {
      if (event.entity !== "request" || event.id !== id) return;
      changed = true;
      wake?.();
    });
    try {
      for (;;) {
        changed = false;
        const row = await requestById(ctx, id);
        if (row.requesterId !== ctx.actor.id)
          forbidden("Only the requester can wait for this answer.");
        const now = ctx.clock?.() ?? ctx.now;
        const result = presentation(row, now);
        const remaining = Math.min(
          end - Date.now(),
          Date.parse(row.deadline) - +now,
        );
        if (
          result.state !== "pending" ||
          remaining <= 0 ||
          ctx.signal?.aborted
        ) {
          await ctx.revalidate?.();
          if (result.state === "fallback" && !row.fallbackAt) {
            const settled = await settleWaitDeadline(ctx, id);
            await ctx.revalidate?.();
            return settled;
          }
          return result;
        }
        // Postgres is authoritative. Re-read periodically if another instance did the write.
        if (changed) continue;
        await new Promise<void>((resolve) => {
          const done = () => {
            clearTimeout(timer);
            ctx.signal?.removeEventListener("abort", done);
            wake = undefined;
            resolve();
          };
          const timer = setTimeout(done, Math.min(remaining, 2_000));
          wake = done;
          ctx.signal?.addEventListener("abort", done, { once: true });
        });
      }
    } finally {
      unsubscribe?.();
    }
  },
});

const acknowledge = defineOp({
  name: "request.ack",
  kind: "write",
  summary: "Mark outcome read.",
  positional: ["id", "outcome"],
  input: z.strictObject({
    id: recordId,
    outcome: z.enum(["fallback", "answered"]),
  }),
  async handler(ctx, { id, outcome }) {
    const row = await requestById(ctx, id);
    if (row.requesterId !== ctx.actor.id)
      forbidden("Only the requester can acknowledge this outcome.");
    if (state(row, ctx.now) !== outcome)
      conflict("The outcome changed. Read the current request.");
    if (row.acknowledged !== outcome)
      await ctx.audit.update("request", row, {
        acknowledged: outcome,
        ...(outcome === "fallback" ? { fallbackAt: row.deadline } : {}),
      });
    return { id, outcome };
  },
});

export async function requestBriefing(ctx: OpContext) {
  const now = ctx.now.toISOString();
  const rows = await ctx.db
    .select()
    .from(request)
    .where(
      and(
        eq(request.requesterId, ctx.actor.id),
        isNull(request.promptKey),
        visibleRequest(await readAreas(ctx.db)),
        requestTaskVisibility(ctx, request.taskId),
        or(
          and(
            isNull(request.answeredAt),
            lte(request.deadline, now),
            or(
              isNull(request.acknowledged),
              ne(request.acknowledged, "fallback"),
            ),
          ),
          and(
            or(
              isNull(request.acknowledged),
              ne(request.acknowledged, "answered"),
            ),
            lte(request.answeredAt, now),
          ),
        ),
      ),
    )
    .orderBy(desc(request.createdAt))
    .limit(21);
  return rows.map((row) => presentation(row, ctx.now));
}

export async function sweepRequests(ctx: RunContext) {
  const areas = await readAreas(ctx.db);
  await rerouteUnavailableHandoffs(ctx);
  const push = ctx.push ?? configuredPush;
  if (push) {
    const near = await ctx.db
      .select()
      .from(request)
      .where(
        and(
          eq(request.riskyFallback, true),
          visibleRequest(areas),
          isNull(request.remindedAt),
          isNull(request.answeredAt),
          gt(request.deadline, ctx.now.toISOString()),
          lte(request.deadline, new Date(+ctx.now + 5 * 60_000).toISOString()),
          lte(request.createdAt, new Date(+ctx.now - 2 * 60_000).toISOString()),
        ),
      )
      .limit(25);
    for (const row of near) {
      const [recipient] = await ctx.db
        .select()
        .from(actor)
        .where(eq(actor.id, row.ownerId));
      if (
        !recipient ||
        recipient.disabledAt ||
        !(await canSeeRequestTask({ ...ctx, actor: recipient }, row.taskId))
      )
        continue;
      await ctx.audit.update("request", row, {
        remindedAt: ctx.now.toISOString(),
      });
      await ctx.audit.flush("Scheduled one deadline reminder.");
      ctx.afterCommit.push((db) =>
        sendPush(db, push, row.ownerId, {
          title: "Frage läuft bald ab",
          body: row.question.question,
          path: `/inbox?r=${row.id}`,
          tag: `zack-request-${row.id}`,
        }),
      );
    }
  }
  const due = await ctx.db
    .select()
    .from(request)
    .where(
      and(
        isNull(request.answeredAt),
        isNull(request.fallbackAt),
        visibleRequest(areas),
        lte(request.deadline, ctx.now.toISOString()),
      ),
    )
    .limit(100);
  for (const row of due) await persistFallback(ctx, row);
}

const connectionWindowMs = 30 * 60_000;

function recentlyConnected(ctx: OpContext, agentId: SQLWrapper) {
  const cutoff = new Date(+ctx.now - connectionWindowMs).toISOString();
  return sql`exists (
    select 1 from ${apiToken} where ${apiToken.actorId} = ${agentId}
      and ${apiToken.revokedAt} is null and ${apiToken.lastUsedAt} >= ${cutoff}
  )`;
}

export async function rerouteUnavailableHandoffs(
  ctx: RunContext,
  targetId?: string,
) {
  const unavailable = await ctx.db
    .select({ row: request, recipient: actor })
    .from(request)
    .innerJoin(actor, eq(actor.id, request.ownerId))
    .where(
      and(
        targetId ? eq(request.targetId, targetId) : isNotNull(request.targetId),
        isNull(request.answeredAt),
        gt(request.deadline, ctx.now.toISOString()),
        requestTaskAvailable(request.taskId),
        sql`not exists (
        select 1 from ${actor} target where target.id = ${request.targetId} and target.disabled_at is null
          and ${recentlyConnected(ctx, sql`target.id`)}
      )`,
      ),
    )
    .limit(100);
  for (const { row, recipient } of unavailable) {
    const rerouted = await ctx.audit.update("request", row, {
      targetId: null,
      reviewerId: null,
      routedAt: null,
      decision: null,
      autonomy: null,
      decidedAt: null,
      question: {
        ...row.question,
        blocker:
          "Der gewählte Agent ist nicht erreichbar. Du kannst direkt antworten.",
      },
    });
    if (
      !recipient.disabledAt &&
      (await canSeeRequestTask({ ...ctx, actor: recipient }, row.taskId))
    )
      await notifyOwner(ctx, rerouted, true);
  }
}

function handoffRoute(
  ctx: RunContext,
  owner: OpContext["actor"],
  target: OpContext["actor"],
  tag: string | null,
) {
  const autonomy = ownerPreset(owner);
  const automatic = owner.id === target.ownerId && autonomy !== "approval";
  const decision: Request["decision"] = automatic
    ? tag && target.capabilityProfile?.allowed.includes(tag)
      ? "standing"
      : "preset"
    : null;
  return {
    targetId: target.id,
    routedAt: ctx.now.toISOString(),
    reviewerId: automatic ? null : target.ownerId,
    decision,
    autonomy: automatic ? autonomy : null,
    decidedAt: automatic ? ctx.now.toISOString() : null,
  };
}

const handoff = defineOp({
  name: "request.handoff",
  kind: "write",
  summary: "File a need; an exact capability can match an agent later.",
  input: z.strictObject({
    need: line(160),
    why: line(160),
    done: line(160),
    form: z.enum(["text", "credential"]),
    capability: slug.optional().describe("Exact capability tag."),
    target: actorRef.optional(),
    slot: slug
      .optional()
      .describe("Registered write-only credential destination."),
    deadline: datetime,
    task: taskRef.optional(),
  }),
  async handler(ctx, input) {
    const owner = await requestOwner(ctx);
    if (!input.target && !input.capability)
      validation("Provide a target agent or a capability tag.");
    if (input.slot) {
      if (input.form !== "credential") validation("A slot takes a credential.");
      requestSlot(input.slot);
    }
    const due = deadlineFor(ctx, input.deadline);
    for (const value of [input.need, input.why, input.done]) requestText(value);
    const taskId =
      input.task === undefined ? null : (await getTask(ctx, input.task)).id;
    await assertRequestTaskVisible(ctx, taskId);
    const tag = input.capability;
    const [target] = await ctx.db
      .select()
      .from(actor)
      .where(
        and(
          input.target
            ? eq(actor.handle, input.target)
            : eq(actor.ownerId, owner.id),
          eq(actor.kind, "agent"),
          isNotNull(actor.ownerId),
          ne(actor.id, ctx.actor.id),
          isNull(actor.disabledAt),
          tag ? sql`${actor.capabilityProfile}->'tags' ? ${tag}` : undefined,
          recentlyConnected(ctx, actor.id),
        ),
      )
      .orderBy(actor.handle)
      .limit(1);
    const route =
      target && (await canSeeRequestTask({ ...ctx, actor: target }, taskId))
        ? handoffRoute(ctx, owner, target, tag ?? null)
        : undefined;
    await limitRequests(ctx);
    const row = await insertRequest(ctx, {
      ownerId: owner.id,
      requesterId: ctx.actor.id,
      ...route,
      taskId,
      handoff: {
        capability: tag ?? null,
        evidenceNeeded: input.done,
        form: input.form,
        target: input.target,
        slot: input.slot,
      },
      question: {
        activity: input.why,
        blocker: route
          ? "Ein Agent kann übernehmen."
          : "Wartet auf einen passenden Agent.",
        question: input.need,
        options: [],
        recommended: "",
        reason: "",
        fallback: "Ich arbeite ohne Übergabe weiter.",
      },
      deadline: due,
    });
    if ((route && !route.decision) || (!route && !tag))
      await notifyOwner(ctx, row);
    return presentation(row, ctx.now);
  },
});

const claim = defineOp({
  name: "request.claim",
  kind: "write",
  summary: "Take a compatible open need.",
  positional: ["id"],
  input: z.strictObject({ id: recordId }),
  async handler(ctx, { id }) {
    const owner = await requestOwner(ctx);
    const row = await requestById(ctx, id, true);
    if (
      row.targetId === ctx.actor.id &&
      row.handoff &&
      state(row, ctx.now) === "pending"
    ) {
      if (!row.decision && row.ownerId !== owner.id)
        forbidden("This handoff is waiting for its owner’s approval.");
      const [requester] = await ctx.db
        .select({ handle: actor.handle })
        .from(actor)
        .where(eq(actor.id, row.requesterId));
      return { ...presentation(row, ctx.now), from: requester?.handle };
    }
    const [available] = await ctx.db
      .select({ id: request.id })
      .from(request)
      .where(and(eq(request.id, id), claimableNeeds(ctx)));
    if (!available || !row.handoff)
      conflict("This need is no longer available to you.");
    const [requestingOwner] =
      row.ownerId === owner.id
        ? [owner]
        : await ctx.db
            .select()
            .from(actor)
            .where(and(eq(actor.id, row.ownerId), isNull(actor.disabledAt)));
    const route = handoffRoute(
      ctx,
      found(requestingOwner, "Active requesting owner"),
      ctx.actor,
      row.handoff.capability,
    );
    const claimed = await ctx.audit.update("request", row, {
      ...route,
      question: { ...row.question, blocker: "Ein Agent kann übernehmen." },
    });
    if (!route.decision) await notifyOwner(ctx, claimed, true);
    else await clearInbox(ctx, id);
    const [requester] = await ctx.db
      .select({ handle: actor.handle })
      .from(actor)
      .where(eq(actor.id, row.requesterId));
    return { ...availablePresentation(claimed, ctx), from: requester?.handle };
  },
});

const decide = defineOp({
  name: "request.decide",
  kind: "write",
  summary: "Owner approval or denial.",
  positional: ["id", "decision"],
  input: z.strictObject({
    id: recordId,
    decision: z.enum(["once", "always", "deny"]),
  }),
  async handler(ctx, { id, decision }) {
    const row = await requestById(ctx, id, true);
    if (
      ctx.actor.kind !== "human" ||
      (row.reviewerId ?? row.ownerId) !== ctx.actor.id
    )
      forbidden("Only the receiving agent’s owner can decide this handoff.");
    if (
      !row.handoff ||
      !row.targetId ||
      state(row, ctx.now) !== "pending" ||
      row.decision
    )
      conflict("This handoff is no longer waiting for approval.");
    if (decision !== "deny") {
      const [target] = await ctx.db
        .select()
        .from(actor)
        .where(
          and(
            eq(actor.id, row.targetId),
            eq(actor.ownerId, ctx.actor.id),
            isNull(actor.disabledAt),
            recentlyConnected(ctx, actor.id),
          ),
        );
      if (!target) conflict("The selected agent is unavailable.");
      if (decision === "always") {
        if (
          row.ownerId !== ctx.actor.id ||
          ownerPreset(ctx.actor) === "approval"
        )
          validation("This handoff takes a one-time decision.");
        const tag = row.handoff.capability;
        const profile = target.capabilityProfile;
        if (!tag || !profile?.tags.includes(tag))
          validation(
            "Standing approval requires an exact tag on this agent's profile.",
          );
        if (!profile.allowed.includes(tag))
          await ctx.audit.update("actor", target, {
            capabilityProfile: {
              ...profile,
              allowed: [...profile.allowed, tag],
            },
          });
      }
    }
    const result = await ctx.audit.update("request", row, {
      decision: decision === "deny" ? "denied" : "once",
      decidedAt: ctx.now.toISOString(),
      ...(decision === "deny"
        ? { answer: "Übergabe abgelehnt.", answeredAt: ctx.now.toISOString() }
        : {}),
    });
    await clearInbox(ctx, id);
    return presentation(result, ctx.now);
  },
});

const deliver = defineOp({
  name: "request.deliver",
  kind: "write",
  summary: "Return the handoff outcome.",
  positional: ["id"],
  input: z.strictObject({
    id: recordId,
    result: line(240),
    evidence: line(240),
    credential: credentialValue.optional(),
  }),
  async handler(ctx, { id, result, evidence, credential }) {
    const row = await requestById(ctx, id, true);
    if (
      row.targetId !== ctx.actor.id ||
      !row.decision ||
      row.decision === "denied" ||
      !row.handoff
    )
      forbidden("Only the approved recipient can deliver this handoff.");
    if (state(row, ctx.now) !== "pending")
      conflict("This handoff is closed or has expired.");
    await assertHandoffRelease(ctx, row);
    if ((row.handoff.form === "credential") !== !!credential)
      validation(
        "Deliver the requested form. Use the private credential field for credentials.",
      );
    if (
      credential &&
      (result.includes(credential) || evidence.includes(credential))
    )
      validation("Keep the credential out of the result and evidence.");
    requestText(result);
    requestText(evidence);
    const secretRef = credential
      ? await deliverCredential(ctx, row, credential)
      : null;
    const completed = await ctx.audit.update("request", row, {
      answer: result,
      evidence,
      secretRef,
      answeredAt: ctx.now.toISOString(),
    });
    return presentation(completed, ctx.now);
  },
});

async function assertHandoffRelease(ctx: RunContext, row: Request) {
  if (
    row.decision === "standing" &&
    !ctx.actor.capabilityProfile?.allowed.includes(
      row.handoff?.capability ?? "",
    )
  )
    forbidden("This capability is no longer authorized.");
  if (
    row.handoff?.capability &&
    !ctx.actor.capabilityProfile?.tags.includes(row.handoff.capability)
  )
    forbidden("This capability is no longer on your profile.");
  if (row.decision === "standing" || row.decision === "preset") {
    const owner = await requestOwner(ctx);
    if (row.ownerId !== owner.id || ownerPreset(owner) === "approval")
      forbidden("This handoff now needs owner approval.");
  }
}

async function deliverCredential(ctx: RunContext, row: Request, value: string) {
  if (!row.handoff?.slot) return sealCredential(ctx, row, value);
  assertPrivateCredentialInput(ctx);
  const slot = requestSlot(row.handoff.slot);
  try {
    await slot.write(
      { db: ctx.db, ownerId: row.ownerId, requestId: row.id },
      value,
    );
  } catch {
    conflict("The credential destination could not save this delivery.");
  }
  return null;
}

const stop = defineOp({
  name: "request.stop",
  kind: "write",
  summary: "Stop a handoff or revoke its delivery.",
  positional: ["id"],
  input: z.strictObject({ id: recordId }),
  async handler(ctx, { id }) {
    const row = await requestById(ctx, id);
    if (
      !row.handoff ||
      ctx.actor.kind !== "human" ||
      ![row.ownerId, row.reviewerId].includes(ctx.actor.id)
    )
      forbidden("Only the involved owners can stop a handoff.");
    if (row.stoppedAt) return presentation(row, ctx.now);
    if (row.secretRef)
      await revokeSecret.handler(ctx, { ref: `secret://${row.secretRef}` });
    if (
      row.handoff.slot &&
      row.answeredAt &&
      row.decision !== "denied" &&
      !row.closedAt
    ) {
      const slot = requestSlot(row.handoff.slot);
      try {
        await slot.revoke({
          db: ctx.db,
          ownerId: row.ownerId,
          requestId: row.id,
        });
      } catch {
        conflict("The credential destination could not revoke this delivery.");
      }
    }
    const now = ctx.now.toISOString();
    const stopped = await ctx.audit.update("request", row, {
      stoppedAt: now,
      answeredAt: row.answeredAt ?? now,
      answer: row.answeredAt ? row.answer : "Übergabe gestoppt.",
      acknowledged: null,
    });
    await clearInbox(ctx, id);
    return presentation(stopped, ctx.now);
  },
});

const setAutonomy = defineOp({
  name: "agent.autonomy",
  mcp: "code-only",
  kind: "write",
  summary: "Set the default for your own agents.",
  positional: ["preset"],
  input: z.strictObject({ preset: autonomyPreset }),
  async handler(ctx, { preset }) {
    if (ctx.actor.kind !== "human")
      forbidden("Only a human can set their agents’ autonomy.");
    if (ownerPreset(ctx.actor) !== preset)
      await ctx.audit.update("actor", ctx.actor, { autonomyPreset: preset });
    const pending = await ctx.db
      .select({ row: request, target: actor })
      .from(request)
      .innerJoin(
        actor,
        and(eq(actor.id, request.targetId), eq(actor.ownerId, ctx.actor.id)),
      )
      .where(
        and(
          eq(request.ownerId, ctx.actor.id),
          isNotNull(request.handoff),
          isNull(request.answeredAt),
          gt(request.deadline, ctx.now.toISOString()),
          preset === "approval"
            ? inArray(request.decision, ["preset", "standing"])
            : isNull(request.decision),
        ),
      );
    for (const { row, target } of pending) {
      if (!(await canSeeRequestTask(ctx, row.taskId))) continue;
      if (preset === "approval") {
        const held = await ctx.audit.update("request", row, {
          decision: null,
          decidedAt: null,
          autonomy: null,
          reviewerId: ctx.actor.id,
        });
        await notifyOwner(ctx, held, true);
      } else if (
        !target.disabledAt &&
        (!row.handoff?.capability ||
          target.capabilityProfile?.tags.includes(row.handoff.capability))
      ) {
        await ctx.audit.update(
          "request",
          row,
          handoffRoute(
            ctx,
            { ...ctx.actor, autonomyPreset: preset },
            target,
            row.handoff?.capability ?? null,
          ),
        );
        await clearInbox(ctx, row.id);
      }
    }
    return { preset };
  },
});

const tagList = z.array(slug).max(8);
export const capabilityProfile = defineOp({
  name: "agent.profile",
  mcp: "code-only",
  kind: "write",
  summary:
    "Set a profile and exact standing handoff tags for an agent you own.",
  positional: ["agent"],
  input: z.strictObject({
    agent: actorRef,
    description: line(
      200,
      "In your own words, what this agent can reach and do.",
    ),
    tags: tagList,
    allowed: tagList
      .optional()
      .describe(
        "Subset of tags that your agents may request without another approval.",
      ),
  }),
  async handler(ctx, input) {
    if (ctx.actor.kind !== "human")
      forbidden("Only a human can manage agent capabilities.");
    const [target] = await ctx.db
      .select()
      .from(actor)
      .where(
        and(
          eq(actor.handle, input.agent),
          eq(actor.ownerId, ctx.actor.id),
          eq(actor.kind, "agent"),
          isNull(actor.disabledAt),
        ),
      );
    const current = found(target, "Owned agent");
    const tags = [...new Set(input.tags)];
    const allowed = [
      ...new Set(
        input.allowed ??
          current.capabilityProfile?.allowed.filter((tag) =>
            tags.includes(tag),
          ) ??
          [],
      ),
    ];
    if (allowed.some((tag) => !tags.includes(tag)))
      validation(
        "Every standing approval must match a capability tag on this profile.",
      );
    const profile = {
      description: requestText(input.description),
      tags,
      allowed,
    };
    await ctx.audit.update("actor", current, { capabilityProfile: profile });
    const redirected = await ctx.db
      .select()
      .from(request)
      .where(
        and(
          eq(request.targetId, current.id),
          eq(request.decision, "standing"),
          isNull(request.answeredAt),
          gt(request.deadline, ctx.now.toISOString()),
        ),
      );
    for (const row of redirected) {
      if (row.handoff?.capability && allowed.includes(row.handoff.capability))
        continue;
      await ctx.audit.update("request", row, {
        decision: "denied",
        decidedAt: ctx.now.toISOString(),
        answer: "Dauerhafte Freigabe wurde entfernt.",
        answeredAt: ctx.now.toISOString(),
      });
    }
    return profile;
  },
});

export async function assignedHandoffs(ctx: OpContext) {
  const rows = await ctx.db
    .select({ row: request, from: actor.handle })
    .from(request)
    .innerJoin(actor, eq(actor.id, request.requesterId))
    .where(
      and(
        eq(request.targetId, ctx.actor.id),
        recentlyConnected(ctx, request.targetId),
        requestTaskVisibility(ctx, request.taskId),
        requestTaskAvailable(request.taskId),
        inArray(request.decision, releasedRequestDecisions),
        isNull(request.answeredAt),
        gt(request.deadline, ctx.now.toISOString()),
      ),
    )
    .orderBy(desc(request.createdAt))
    .limit(21);
  return rows.map(({ row, from }) => ({ ...presentation(row, ctx.now), from }));
}

export async function availableHandoffs(ctx: OpContext) {
  const rows = await ctx.db
    .select({ row: request, from: actor.handle })
    .from(request)
    .innerJoin(actor, eq(actor.id, request.requesterId))
    .where(and(claimableNeeds(ctx), requestTaskVisibility(ctx, request.taskId)))
    .orderBy(asc(request.deadline), asc(request.createdAt), asc(request.id))
    .limit(11);
  return rows.map(({ row, from }) => ({
    id: row.id,
    from,
    need:
      row.ownerId === ctx.actor.ownerId
        ? row.question.question
        : pendingCrossOwnerTitle,
    capability: row.handoff?.capability,
    deadline: row.deadline,
  }));
}

function deadlineFor(ctx: OpContext, deadline: string) {
  const end = Date.parse(deadline);
  if (end <= +ctx.now || end > +ctx.now + 7 * 86_400_000)
    validation("Set a future deadline within seven days.");
  return new Date(end).toISOString();
}

type HumanPrompt = Pick<
  typeof request.$inferInsert,
  "approval" | "action" | "clarify"
>;
async function createHumanPrompt(
  ctx: RunContext,
  input: {
    title: string;
    activity: string;
    where: string;
    fallback: string;
    taskId: string | null;
    deadline: string;
    kind: HumanPrompt;
  },
) {
  const owner = await requestOwner(ctx);
  await assertRequestTaskVisible(ctx, input.taskId);
  await limitRequests(ctx);
  const row = await insertRequest(ctx, {
    ...input.kind,
    ownerId: owner.id,
    requesterId: ctx.actor.id,
    taskId: input.taskId,
    deadline: deadlineFor(ctx, input.deadline),
    question: {
      question: requestText(input.title),
      activity: requestText(input.activity),
      blocker: requestText(input.where),
      fallback: requestText(input.fallback),
      recommended: "",
      reason: "",
      options: [],
    },
  });
  await notifyOwner(ctx, row);
  return presentation(row, ctx.now);
}

const approval = defineOp({
  name: "request.approval",
  kind: "write",
  summary: "Review exact values.",
  input: z.strictObject({
    payload: approvalPayload,
    task: taskRef.optional(),
    deadline: datetime,
  }),
  async handler(ctx, input) {
    if (
      input.payload.kind === "run-task" &&
      !(await isAreaOn(ctx.db, "runner"))
    )
      throw areaDisabled("runner");
    const frozen = freezeApproval(input.payload);
    if ((await effectiveActionMode(ctx, frozen.payload.kind)) === "never")
      forbidden(
        "Your action policy forbids this step. Ask your owner to review the policy.",
      );
    const linked =
      input.task === undefined ? null : await getTask(ctx, input.task);
    return createHumanPrompt(ctx, {
      title: frozen.payload.target,
      activity: "Warte auf deine Freigabe.",
      where: "",
      fallback: "Ich führe den Schritt nicht aus.",
      taskId: linked?.id ?? null,
      deadline: input.deadline,
      kind: { approval: frozen },
    });
  },
});

const takeover = defineOp({
  name: "request.takeover",
  kind: "write",
  summary: "Request one human action.",
  input: z.strictObject({
    instruction: line(160),
    where: line(160),
    task: taskRef.optional(),
    deadline: datetime,
  }),
  async handler(ctx, input) {
    const linked =
      input.task === undefined ? null : await getTask(ctx, input.task);
    return createHumanPrompt(ctx, {
      title: input.instruction,
      activity: "Bitte übernimm kurz.",
      where: input.where,
      fallback: "Ich warte mit diesem Schritt.",
      taskId: linked?.id ?? null,
      deadline: input.deadline,
      kind: { action: { where: requestText(input.where) } },
    });
  },
});

const clarify = defineOp({
  name: "request.clarify",
  kind: "write",
  summary: "Bundle up to three ambiguities.",
  input: z.strictObject({
    task: taskRef,
    questions: z
      .array(
        z.strictObject({
          question: questionFields.question,
          options,
          recommended: questionFields.recommended,
        }),
      )
      .min(1)
      .max(3),
    deadline: datetime,
  }),
  async handler(ctx, input) {
    const linked = await getTask(ctx, input.task);
    if (linked.assigneeId !== ctx.actor.id)
      forbidden("Clarify a task assigned to you.");
    const q = input.questions;
    const normalize = (value: string) => value.trim().toLocaleLowerCase("de");
    if (new Set(q.map((item) => normalize(item.question))).size !== q.length)
      validation("Ask each clarification only once.");
    for (const item of q) {
      if (!item.options.includes(item.recommended))
        validation(
          "Set recommended to one exact option for every clarification.",
        );
      for (const text of [item.question, ...item.options]) requestText(text);
      if (
        linked.clarifications?.some(
          (entry) => normalize(entry.question) === normalize(item.question),
        )
      )
        validation(
          "This task already has an answer to that question. Read the Stand and history.",
        );
    }
    const [existing] = await ctx.db
      .select({ id: request.id })
      .from(request)
      .where(
        and(
          eq(request.taskId, linked.id),
          isNull(request.answeredAt),
          gt(request.deadline, ctx.now.toISOString()),
          sql`${request.clarify} is not null`,
        ),
      )
      .limit(1);
    if (existing)
      conflict("A clarification card is already open for this task.");
    return createHumanPrompt(ctx, {
      title: linked.title,
      activity: "Bevor ich anfange, kläre ich den Auftrag.",
      where: "",
      fallback: "Ich warte mit dem unklaren Teil.",
      taskId: linked.id,
      deadline: input.deadline,
      kind: { clarify: q },
    });
  },
});

/** Call this in the dispatch transaction before executing the exact reviewed hub action. */
export async function consumeRequestApproval(
  ctx: RunContext,
  id: string,
  payload: z.output<typeof approvalPayload>,
) {
  const row = await requestById(ctx, id, true);
  const { fingerprint } = freezeApproval(payload);
  if (
    row.requesterId !== ctx.actor.id ||
    row.approval?.resource ||
    !row.approval?.payload ||
    row.approval.fingerprint !== fingerprint
  )
    forbidden("This approval does not cover the requested action.");
  if ((await effectiveActionMode(ctx, payload.kind)) === "never")
    forbidden("Your action policy forbids this step.");
  if (
    row.verdict !== "yes" ||
    row.consumedAt ||
    Date.parse(row.deadline) <= +ctx.now
  )
    conflict(
      "This action needs an unexpired, unused approval with verdict yes.",
    );
  return ctx.audit.update(
    "request",
    row,
    { consumedAt: ctx.now.toISOString() },
    true,
  );
}

/** The caller constructs the payload from actual dispatch inputs inside its write transaction. */
export async function authorizeActionDispatch(
  ctx: RunContext,
  payload: z.output<typeof approvalPayload>,
  { taskId }: { taskId: string | null },
) {
  const mode = await effectiveActionMode(ctx, payload.kind);
  if (mode === "never") forbidden("Your action policy forbids this dispatch.");
  if (mode === "self") return;
  const { fingerprint } = freezeApproval(payload);
  const [approved] = await ctx.db
    .select({ id: request.id })
    .from(request)
    .where(
      and(
        eq(request.requesterId, ctx.actor.id),
        taskId ? eq(request.taskId, taskId) : isNull(request.taskId),
        sql`${request.approval}->>'fingerprint' = ${fingerprint}`,
        eq(request.verdict, "yes"),
        isNull(request.consumedAt),
        isNull(request.closedAt),
        gt(request.deadline, ctx.now.toISOString()),
      ),
    )
    .orderBy(desc(request.createdAt))
    .limit(1);
  if (!approved)
    conflict("This dispatch needs approval for its exact payload.");
  await consumeRequestApproval(ctx, approved.id, payload);
}

const consume = defineOp({
  name: "request.consume",
  kind: "write",
  summary: "Redeem against the exact payload.",
  positional: ["id"],
  input: z.strictObject({ id: recordId, payload: approvalPayload }),
  async handler(ctx, input) {
    if (input.payload.kind === "run-task")
      validation("Run approval is consumed by run.start.");
    const row = await consumeRequestApproval(ctx, input.id, input.payload);
    return { id: row.id, consumedAt: row.consumedAt };
  },
});

export const requestOps = [
  ask,
  answer,
  wait,
  acknowledge,
  list,
  reportPrompt,
  handoff,
  claim,
  decide,
  deliver,
  stop,
  setAutonomy,
  capabilityProfile,
  setActionPolicy,
  approval,
  takeover,
  clarify,
  consume,
] as const;
