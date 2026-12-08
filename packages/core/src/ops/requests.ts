import {
  and,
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
import { writeTransaction } from "../db/index.ts";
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

import {
  assertRequestTaskAvailable,
  assertRequestTaskVisible,
  canSeeRequestTask,
  requestTaskAvailable,
  requestTaskVisibility,
} from "./request-access.ts";
import { actionMode, setActionPolicy } from "./request-policy.ts";
import { credentialValue, sealCredential } from "./request-secrets.ts";
import { requestLine as line, requestText } from "./request-text.ts";

type Request = typeof request.$inferSelect;

const questionFields = {
  activity: line(160, "What you are doing, in plain German."),
  blocker: line(160, "What prevents progress."),
  question: line(160, "The one question to answer."),
  options,
  recommended: line(120, "One exact option to recommend."),
  reason: line(160, "Why you recommend it."),
  fallback: line(160, "What you will do yourself at the deadline."),
};

function state(row: Request, now: Date) {
  if (row.answeredAt) return "answered";
  if (row.fallbackAt || Date.parse(row.deadline) <= +now) return "fallback";
  return "pending";
}

const presentation = (row: Request, now: Date) => ({
  ...row,
  credentialRef: row.secretRef ? `secret://${row.secretRef}` : null,
  state: state(row, now),
});

async function requestById(ctx: OpContext, id: string, actionable = false) {
  const [row] = await ctx.db
    .select()
    .from(request)
    .where(and(eq(request.id, id), requestTaskVisibility(ctx, request.taskId)));
  const result = found(row, "Request");
  if (actionable) {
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

async function notifyOwner(ctx: RunContext, row: Request, rerouted = false) {
  if (row.taskId) {
    const [recipient] = await ctx.db
      .select()
      .from(actor)
      .where(eq(actor.id, row.ownerId));
    if (!recipient || recipient.disabledAt)
      forbidden("This request has no active human recipient.");
    await assertRequestTaskVisible({ ...ctx, actor: recipient }, row.taskId);
  }
  const [existing] = rerouted
    ? await ctx.db
        .select()
        .from(inboxItem)
        .where(eq(inboxItem.requestId, row.id))
    : [];
  if (existing) {
    await ctx.audit.update("inbox_item", existing, {
      clearedAt: null,
      action: "request-rerouted",
      createdAt: ctx.now.toISOString(),
    });
  } else {
    await ctx.audit.insert("inbox_item", {
      kind: "request",
      actorId: row.ownerId,
      taskId: row.taskId,
      requestId: row.id,
      title: row.question.question,
    });
  }
  const push = ctx.push ?? configuredPush;
  if (push)
    ctx.afterCommit.push((db) =>
      sendPush(db, push, row.ownerId, {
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
        tag: `zack-request-${row.id}`,
      }),
    );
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

async function limitRequests(ctx: OpContext) {
  const recent = await ctx.db
    .select({ id: request.id })
    .from(request)
    .where(
      and(
        eq(request.requesterId, ctx.actor.id),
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
  summary:
    "Ask your human one German question with a recommendation and timed fallback.",
  input: z.strictObject({
    ...questionFields,
    deadline: datetime,
    riskyFallback: z
      .boolean()
      .optional()
      .describe(
        "Send one near-deadline reminder only if the fallback is risky.",
      ),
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
  summary: "Report a harness prompt. Only installed hooks should call this.",
  input: z.strictObject({
    harness: z.enum(["claude", "codex", "gemini"]),
    machine: line(120, "Local machine name."),
    cwd: line(240, "Working directory."),
    session: line(120, "Harness session ID."),
    key: z.string().regex(/^[a-f0-9]{64}$/),
    label: line(
      160,
      "Safe prompt label. Omit command text and tool arguments.",
    ),
    choices: options
      .optional()
      .describe("Single-select Claude question choices, if answerable here."),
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

const list = defineOp({
  name: "request.list",
  kind: "read",
  summary: "List your requests, or open a request by UUID or task.",
  input: z.strictObject({
    id: recordId.optional(),
    task: taskRef.optional(),
    open: z.boolean().optional().describe("Only unresolved requests."),
    before: recordId
      .optional()
      .describe("Cursor returned by the previous page."),
    limit: z
      .number()
      .int()
      .min(1)
      .max(50)
      .optional()
      .describe("Requests per page (default 25)."),
  }),
  async handler(ctx, input) {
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
          or(
            eq(request.ownerId, ctx.actor.id),
            eq(request.requesterId, ctx.actor.id),
            and(
              eq(request.targetId, ctx.actor.id),
              inArray(request.decision, ["once", "standing"]),
            ),
          ),
          requestTaskVisibility(ctx, request.taskId),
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
        ...presentation(row, ctx.now),
        from,
        to,
        task,
      })),
      before: rows.length > limit ? rows[limit - 1].row.id : null,
    };
  },
});

async function clearInbox(ctx: RunContext, id: string) {
  const [item] = await ctx.db
    .select()
    .from(inboxItem)
    .where(eq(inboxItem.requestId, id));
  if (item && !item.clearedAt)
    await ctx.audit.update("inbox_item", item, {
      clearedAt: ctx.now.toISOString(),
      action: "answered",
    });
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
  const now = ctx.now.toISOString();
  for (const row of active) {
    await ctx.audit.update("request", row, {
      closedAt: now,
      answeredAt: row.answeredAt ?? now,
      answer: row.answeredAt
        ? row.answer
        : "Die Aufgabe wurde in den Papierkorb gelegt.",
    });
    await clearInbox(ctx, row.id);
  }
}

const answer = defineOp({
  name: "request.answer",
  kind: "write",
  summary: "Answer an Inbox question with an option or a short reply.",
  positional: ["id", "reply"],
  input: z.strictObject({
    id: recordId,
    reply: line(240, "One option or short free text.").optional(),
    credential: credentialValue.optional(),
    verdict: z.enum(["yes", "change", "no"]).optional(),
    selections: z
      .array(line(120, "One exact option per clarification in order."))
      .min(1)
      .max(3)
      .optional(),
  }),
  async handler(ctx, { id, reply, credential, verdict, selections }) {
    const row = await requestById(ctx, id, true);
    if (ctx.actor.kind !== "human" || row.ownerId !== ctx.actor.id)
      forbidden("Only the addressed person can answer this question.");
    if (row.handoff && row.targetId)
      conflict("Use request.decide to review an agent handoff.");
    if (row.approval) {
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
          actionMode(requester, row.approval.payload.kind) === "never"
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
        JSON.stringify(row.selections) === JSON.stringify(selections ?? null)
      )
        return presentation(row, ctx.now);
      conflict("This question already has an answer.");
    }
    if (credential && reply?.includes(credential))
      validation("Keep the credential out of the reply text.");
    const text = reply ? requestText(reply) : null;
    const secretRef = credential
      ? await sealCredential(ctx, row, credential)
      : null;
    const result = await ctx.audit.update("request", row, {
      secretRef,
      verdict,
      selections,
      fallbackAt: state(row, ctx.now) === "fallback" ? row.deadline : null,
      answer: text,
      answeredAt: ctx.now.toISOString(),
    });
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
  if (row.prompt || row.approval || row.targetId) await clearInbox(ctx, row.id);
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
  summary: "Wait up to 12 seconds for your answer or deadline fallback.",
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
  summary:
    "Acknowledge the answer or fallback after reading it in wait or prime.",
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
  await rerouteUnavailableHandoffs(ctx);
  const push = ctx.push ?? configuredPush;
  if (push) {
    const near = await ctx.db
      .select()
      .from(request)
      .where(
        and(
          eq(request.riskyFallback, true),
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
      decision: null,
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

const handoff = defineOp({
  name: "request.handoff",
  kind: "write",
  summary:
    "Ask a capable agent for work. Your owner reviews it unless a standing rule matches.",
  input: z.strictObject({
    need: line(160, "What you need, in plain German."),
    why: line(160, "Why it is needed."),
    done: line(160, "What completion evidence should show."),
    form: z.enum(["text", "credential"]),
    capability: slug
      .optional()
      .describe("Exact capability tag; also scopes standing approval."),
    target: actorRef.optional().describe("Specific agent handle if known."),
    deadline: datetime,
    task: taskRef.optional(),
  }),
  async handler(ctx, input) {
    const owner = await requestOwner(ctx);
    if (!input.target && !input.capability)
      validation("Provide a target agent or a capability tag.");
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
          eq(actor.ownerId, owner.id),
          eq(actor.kind, "agent"),
          ne(actor.id, ctx.actor.id),
          isNull(actor.disabledAt),
          input.target ? eq(actor.handle, input.target) : undefined,
          tag ? sql`${actor.capabilityProfile}->'tags' ? ${tag}` : undefined,
          recentlyConnected(ctx, actor.id),
        ),
      )
      .orderBy(
        ...(tag
          ? [
              desc(
                sql`coalesce(${actor.capabilityProfile}->'allowed' ? ${tag}, false)`,
              ),
            ]
          : []),
        actor.handle,
      )
      .limit(1);
    const allowed = !!(tag && target?.capabilityProfile?.allowed.includes(tag));
    await limitRequests(ctx);
    const row = await insertRequest(ctx, {
      ownerId: owner.id,
      requesterId: ctx.actor.id,
      targetId: target?.id,
      decision: allowed ? "standing" : null,
      decidedAt: allowed ? ctx.now.toISOString() : null,
      taskId,
      handoff: {
        capability: tag ?? null,
        evidenceNeeded: input.done,
        form: input.form,
      },
      question: {
        activity: input.why,
        blocker: target
          ? "Ein Agent kann übernehmen."
          : "Kein passender verbundener Agent gefunden.",
        question: input.need,
        options: [],
        recommended: "",
        reason: "",
        fallback: "Ich arbeite ohne Übergabe weiter.",
      },
      deadline: due,
    });
    if (!allowed) await notifyOwner(ctx, row);
    return presentation(row, ctx.now);
  },
});

const decide = defineOp({
  name: "request.decide",
  kind: "write",
  summary: "As owner, allow a handoff once or by exact capability, or deny it.",
  positional: ["id", "decision"],
  input: z.strictObject({
    id: recordId,
    decision: z.enum(["once", "always", "deny"]),
  }),
  async handler(ctx, { id, decision }) {
    const row = await requestById(ctx, id, true);
    if (ctx.actor.kind !== "human" || row.ownerId !== ctx.actor.id)
      forbidden("Only the owner can decide a handoff.");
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
  summary: "Complete an approved handoff with a concise result and evidence.",
  positional: ["id"],
  input: z.strictObject({
    id: recordId,
    result: line(240, "Short German result for the requester and owner."),
    evidence: line(240, "Evidence that completion criteria were met."),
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
      ? await sealCredential(ctx, row, credential)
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

const tagList = z.array(slug).max(8);
export const capabilityProfile = defineOp({
  name: "agent.profile",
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
    .select()
    .from(request)
    .where(
      and(
        eq(request.targetId, ctx.actor.id),
        recentlyConnected(ctx, request.targetId),
        requestTaskVisibility(ctx, request.taskId),
        requestTaskAvailable(request.taskId),
        inArray(request.decision, ["standing", "once"]),
        isNull(request.answeredAt),
        gt(request.deadline, ctx.now.toISOString()),
      ),
    )
    .orderBy(desc(request.createdAt))
    .limit(21);
  return rows.map((row) => presentation(row, ctx.now));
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
  summary: "Ask for approval of an exact action.",
  input: z.strictObject({
    payload: approvalPayload,
    task: taskRef.optional(),
    deadline: datetime,
  }),
  async handler(ctx, input) {
    const frozen = freezeApproval(input.payload);
    if (actionMode(ctx.actor, frozen.payload.kind) === "never")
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
  summary:
    "Ask your human to do one short local action and confirm when it is done.",
  input: z.strictObject({
    instruction: line(160, "Exactly what your human should do."),
    where: line(160, "Where to do it, e.g. browser or device."),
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
  summary:
    "Clarify up to three concrete task ambiguities in one card before starting.",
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
    !row.approval?.payload ||
    row.approval.fingerprint !== fingerprint
  )
    forbidden("This approval does not cover the requested action.");
  if (actionMode(ctx.actor, payload.kind) === "never")
    forbidden("Your action policy forbids this step.");
  if (
    row.verdict !== "yes" ||
    row.consumedAt ||
    Date.parse(row.deadline) <= +ctx.now
  )
    conflict(
      "This action needs an unexpired, unused approval with verdict yes.",
    );
  return ctx.audit.update("request", row, {
    consumedAt: ctx.now.toISOString(),
  });
}

/** The caller constructs the payload from actual dispatch inputs inside its write transaction. */
export async function authorizeActionDispatch(
  ctx: RunContext,
  payload: z.output<typeof approvalPayload>,
  { taskId, background }: { taskId: string | null; background: boolean },
) {
  const mode = actionMode(ctx.actor, payload.kind);
  if (mode === "never") forbidden("Your action policy forbids this dispatch.");
  if (mode === "self" && (!background || payload.kind === "run-task")) return;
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
  summary:
    "Consume approval for the exact reviewed action once before execution.",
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
  decide,
  deliver,
  capabilityProfile,
  setActionPolicy,
  approval,
  takeover,
  clarify,
  consume,
] as const;
