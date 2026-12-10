import {
  type Actor,
  canSeeRequestTask,
  inboxRoleSql,
  invokeOp,
  isAreaOn,
  languageOfActor,
  requestArea,
  requestParticipant,
  schema,
  taskIsRecord,
} from "@zack/core";
import { createAction, statusName } from "@zack/core/agent";
import {
  isBurstCard,
  requestRole,
  waitingCards,
  waitingCount,
} from "@zack/core/inbox-cards";
import { renderRequestCopy, requestOptionLabel } from "@zack/core/inbox-copy";
import { type PlainKey, t } from "@zack/i18n";
import { and, eq, isNull, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { actionRow, context, docUrl, mrkdwnTask, taskUrl } from "./blocks";
import { type Block, escapeSlack, slackClient } from "./client";
import type { SlackConfig } from "./config";
import type { Job, Runtime } from "./conversation";
import { createUserLookup, slackUserFor, unmappedHint } from "./identity";
import { once, postOnce, RetryLater } from "./outbox";

const tz = () => process.env.ZACK_TZ ?? "Europe/Berlin";
const requestDeadlineFormat = new Intl.DateTimeFormat("de-DE", {
  dateStyle: "short",
  timeStyle: "short",
  timeZone: tz(),
});

const queuedCreator = alias(schema.actor, "queued_creator");
const queuedAssignee = alias(schema.actor, "queued_assignee");

/** Queues one DM job per new inbox item or resolved blocker; the job id dedupes. */
export async function scanNotifications(runtime: Runtime) {
  // An agent's own record waits for nobody, so it is never queued.
  const records = runtime.db
    .select({ id: schema.inboxItem.id })
    .from(schema.inboxItem)
    .innerJoin(schema.task, eq(schema.task.id, schema.inboxItem.taskId))
    .innerJoin(queuedCreator, eq(queuedCreator.id, schema.task.creatorId))
    .leftJoin(queuedAssignee, eq(queuedAssignee.id, schema.task.assigneeId))
    .where(
      and(
        isNull(schema.inboxItem.clearedAt),
        sql`${inboxRoleSql(schema.inboxItem, schema.task, queuedCreator, queuedAssignee)} = 'record'`,
      ),
    );
  await runtime.db.execute(sql`
    insert into ${schema.slackJob} (id, payload)
    select case
             when i.action like 'request-rerouted:%' then 'notify:' || i.id || ':' || i.action
             when i.action = 'request-rerouted' then 'notify:reroute:' || i.id
             else 'notify:' || i.id
           end,
           jsonb_build_object('kind', 'notify', 'item', i.id, 'revision', i.action)
    from ${schema.inboxItem} i
    join ${schema.actor} a on a.id = i.actor_id
    where i.cleared_at is null
      and i.created_at > now() - interval '2 hours'
      and a.kind = 'human' and a.disabled_at is null
      and i.id not in (${records})
    on conflict do nothing`);
  await runtime.db.execute(sql`
    insert into ${schema.slackJob} (id, payload)
    select 'notify:event:' || e.id, jsonb_build_object('kind', 'notify', 'event', e.id)
    from ${schema.event} e
    where e.op = 'task.unblock' and e.reverts_id is null
      and e.at > now() - interval '2 hours'
    on conflict do nothing`);
}

type Button = {
  yes: string;
  no?: string;
  op: string;
  input: Record<string, unknown>;
  declineOp?: string;
  declineInput?: Record<string, unknown>;
  label: string;
  style?: "primary" | "danger";
};

async function actorById(runtime: Runtime, id: string | null | undefined) {
  if (!id) return undefined;
  const [row] = await runtime.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.id, id));
  return row;
}

export async function runNotify(
  runtime: Runtime,
  config: SlackConfig,
  job: Job,
  payload: Record<string, unknown>,
) {
  const { db } = runtime;
  const client = slackClient(config);
  let recipient: Actor | undefined;
  let lines: string[] = [];
  let buttons: Button[] = [];
  let options: string[] = [];
  let multiple: string[] | undefined;
  let itemId: string | undefined;
  let task: typeof schema.task.$inferSelect | undefined;
  let recoveryRunId: string | null = null;
  let requestId: string | undefined;
  let replyCard = false;
  let numberedOptions = false;
  let requestSections: string[] = [];
  let threadHint: PlainKey | undefined;
  let handoffDecisions: ("once" | "deny")[] = [];

  if (typeof payload.event === "string") {
    const [event] = await db
      .select()
      .from(schema.event)
      .where(eq(schema.event.id, payload.event));
    [task] = event
      ? await db
          .select()
          .from(schema.task)
          .where(eq(schema.task.id, event.entityId))
      : [];
    recipient = await actorById(runtime, task?.assigneeId);
    if (!task || !recipient || recipient.id === event.actorId) return true;
    if (["done", "trash", "draft"].includes(task.status)) return true;
    const by = await actorById(runtime, event.actorId);
    lines = [
      `*Blocker gelöst*${by ? ` von @${by.handle}` : ""}: ${mrkdwnTask(config, task)}`,
    ];
    if (task.status !== "doing")
      buttons = [
        {
          yes: "Starten",
          op: "task.status",
          input: { id: task.num, status: "doing" },
          label: `Z-${task.num} gestartet`,
          style: "primary",
        },
      ];
  } else {
    const [item] = await db
      .select()
      .from(schema.inboxItem)
      .where(eq(schema.inboxItem.id, String(payload.item)));
    if (!item || item.clearedAt) return true;
    if (
      item.requestId &&
      (payload.revision !== undefined ||
        item.action?.startsWith("request-rerouted:")) &&
      payload.revision !== item.action
    )
      return true;
    itemId = item.id;
    replyCard =
      !!item.requestId || item.kind === "approval" || item.kind === "answer";
    numberedOptions = !!item.requestId || item.kind === "answer";
    recipient = await actorById(runtime, item.actorId);
    if (item.requestId && recipient) {
      // The same reader check as inbox.list: a card whose recipient is no
      // longer a participant (a former reviewer) is never sent.
      const [row] = await db
        .select()
        .from(schema.request)
        .where(
          and(
            eq(schema.request.id, item.requestId),
            requestParticipant({ actor: recipient, now: new Date() }),
          ),
        );
      // Only a card that asks its recipient now (the Inbox role, as push).
      if (!row || requestRole(row, recipient.id, new Date()) !== "blocker")
        return true;
      if (
        !(await canSeeRequestTask(
          {
            ...runtime,
            actor: recipient,
            via: "slack",
            now: new Date(),
          },
          row.taskId,
        ))
      )
        return true;
      const area = requestArea(row);
      if (area && !(await isAreaOn(db, area))) throw new RetryLater(30);
      requestId = row.id;
      const [author, target] = await Promise.all([
        actorById(runtime, row.requesterId),
        actorById(runtime, row.targetId),
      ]);
      const language = await languageOfActor(db, recipient);
      const q = renderRequestCopy(row, language).question;
      recoveryRunId = row.recoveryRunId;
      const deadline = requestDeadlineFormat.format(new Date(row.deadline));
      lines = [
        `*${row.handoff ? "Übergabe" : "Frage"} von @${escapeSlack(author?.handle ?? "agent")}${target ? ` an @${escapeSlack(target.handle)}` : ""}* · <${config.appUrl}/inbox?r=${row.id}|In Zack öffnen>`,
      ];
      requestSections = [
        `*${escapeSlack(q.question)}*`,
        ...(row.approval ||
        row.action ||
        row.clarify ||
        row.handoff ||
        row.prompt
          ? []
          : [
              escapeSlack(
                t(language, "slackThread.recommended", {
                  option: requestOptionLabel(
                    recoveryRunId,
                    q.recommended,
                    language,
                  ),
                }),
              ),
            ]),
        [
          q.activity,
          q.blocker,
          ...(!row.approval &&
          !row.action &&
          !row.clarify &&
          !row.handoff &&
          !row.prompt
            ? [q.reason]
            : []),
        ]
          .map(escapeSlack)
          .join("\n"),
        `Ohne Antwort bis ${deadline}: ${escapeSlack(q.fallback)}`,
      ];
      threadHint = "slackThread.hint";
      if (row.approval) {
        if (!row.approval.payload) return true;
        lines = [
          `*Freigabe von @${escapeSlack(author?.handle ?? "agent")}* · <${config.appUrl}/inbox?r=${row.id}|Exakte Aktion in Zack prüfen>`,
        ];
        requestSections = [
          escapeSlack(row.approval.payload.target).slice(0, 3_000),
        ];
        threadHint = "slackThread.approval";
      } else if (row.clarify) {
        requestSections.splice(
          1,
          0,
          ...row.clarify.map((question) =>
            [
              `*${escapeSlack(question.question)}*`,
              ...question.options.map(
                (option, index) => `${index + 1}. ${escapeSlack(option)}`,
              ),
            ].join("\n"),
          ),
        );
        threadHint = "slackThread.clarify";
      } else if (row.action) {
        options = ["Erledigt"];
        threadHint = "slackThread.buttons";
      } else if (row.handoff) {
        requestSections.splice(
          2,
          0,
          `Fertig, wenn: ${escapeSlack(row.handoff.evidenceNeeded)}`,
        );
        if (row.handoff.form === "credential" || row.handoff.slot) {
          threadHint = "slackThread.inbox";
        } else if (target?.kind === "agent") {
          handoffDecisions = ["once", "deny"];
          options = ["Einmal erlauben", "Ablehnen"];
          threadHint = "slackThread.buttons";
        } else options = q.options;
      } else {
        if (row.prompt) {
          requestSections.splice(
            2,
            0,
            escapeSlack(row.prompt.cwd),
            `Sitzung ${escapeSlack(row.prompt.session)}`,
          );
          if (!row.prompt.interactive) threadHint = "slackThread.terminal";
        }
        if (q.multiple) {
          multiple = q.options;
          threadHint = "slackThread.buttons";
        } else options = q.options;
        if (row.recoveryRunId) threadHint = "slackThread.buttons";
      }
    } else {
      [task] = item.taskId
        ? await db
            .select()
            .from(schema.task)
            .where(eq(schema.task.id, item.taskId))
        : [];
      if (!recipient || !task || ["done", "trash"].includes(task.status))
        return true;
      // Who caused it, and was it the recipient themself (directly or via their Slack session)?
      const [cause] = await db
        .select()
        .from(schema.event)
        .where(
          sql`${schema.event.changes} @> ${JSON.stringify([{ entity: "inbox_item", id: item.id }])}::jsonb`,
        )
        .limit(1);
      const by = await actorById(runtime, cause?.actorId);
      if (
        by &&
        (by.id === recipient.id ||
          (by.ownerId === recipient.id && cause?.via === "slack"))
      )
        return true;
      if (task.sourceId) {
        const [source] = await db
          .select()
          .from(schema.source)
          .where(eq(schema.source.id, task.sourceId));
        // Extracted in the recipient's own Slack turn (by them or their agent):
        // the drafts are already in that thread.
        const author = source?.meta?.slackJobId
          ? await actorById(runtime, source.createdBy)
          : undefined;
        if (
          author &&
          (author.id === recipient.id || author.ownerId === recipient.id)
        )
          return true;
      }
      const from = by ? ` von @${by.handle}` : "";
      const ref = mrkdwnTask(config, task);
      const id = task.num;
      switch (item.kind) {
        case "assigned":
          lines = [
            cause?.op === "task.decline"
              ? `*Zurückgegeben*${from}: ${ref}`
              : `*Neu für dich*${from}: ${ref}`,
          ];
          buttons = [
            {
              yes: "Starten",
              op: "task.status",
              input: { id, status: "doing" },
              no: "Zurückgeben",
              declineOp: "task.decline",
              declineInput: { id },
              label: `Z-${id}`,
              style: "primary",
            },
          ];
          break;
        case "approval":
          lines = [`*Wartet auf deine Freigabe*${from}: ${ref}`];
          buttons = [
            {
              yes: "Abschließen",
              op: "task.approve",
              input: { id },
              no: "Zurückschicken",
              declineOp: "task.reject",
              declineInput: { id },
              label: `Z-${id} abgeschlossen`,
              style: "primary",
            },
          ];
          break;
        case "draft":
          // An agent's own record waits for nobody: listed in Zack, not sent.
          if (await taskIsRecord(db, task)) return true;
          lines = [`*Entwurf*${from}: ${ref}`];
          buttons = [
            {
              yes: "Übernehmen",
              op: "task.approve",
              input: { id },
              no: "Verwerfen",
              declineOp: "task.reject",
              declineInput: { id },
              label: `Z-${id} übernommen`,
              style: "primary",
            },
          ];
          break;
        case "suggestion": {
          const [comment] = item.commentId
            ? await db
                .select()
                .from(schema.comment)
                .where(eq(schema.comment.id, item.commentId))
            : [];
          if (!comment || comment.resolvedAt) return true;
          const patch = comment.patch ?? {};
          lines = [
            `*Änderungsvorschlag*${from} für ${ref}`,
            ...(patch.title ? [`Titel → ${escapeSlack(patch.title)}`] : []),
            ...(patch.body
              ? [`Text → ${escapeSlack(patch.body.slice(0, 300))}`]
              : []),
            ...(patch.side
              ? [
                  t(
                    await languageOfActor(db, recipient),
                    patch.side === "sales"
                      ? "projectTaskSide.moveSales"
                      : "projectTaskSide.moveProduct",
                  ),
                ]
              : []),
          ];
          buttons = [
            {
              yes: "Übernehmen",
              op: "suggestion.apply",
              input: { id: comment.id },
              no: "Verwerfen",
              declineOp: "suggestion.dismiss",
              declineInput: { id: comment.id },
              label: `Vorschlag für Z-${id}`,
              style: "primary",
            },
          ];
          break;
        }
        case "answer":
          if (task.answer || !task.options?.length) return true;
          lines = [`*Frage an dich*${from}: ${ref}`];
          if (task.multiple) multiple = task.options;
          else options = task.options.slice(0, 4);
          break;
        case "expiry":
          lines = [`*Läuft ab*: ${ref} liegt seit einer Woche im Backlog.`];
          buttons = [
            {
              yes: "Verlängern",
              op: "task.extend",
              input: { id },
              no: "Wegwerfen",
              declineOp: "task.status",
              declineInput: { id, status: "trash" },
              label: `Z-${id} verlängert`,
            },
          ];
          break;
        case "mention": {
          const [comment] = item.commentId
            ? await db
                .select()
                .from(schema.comment)
                .where(eq(schema.comment.id, item.commentId))
            : [];
          lines = [
            `*Erwähnt*${from} in ${ref}`,
            ...(comment
              ? [`> ${escapeSlack(comment.body.slice(0, 300))}`]
              : []),
          ];
          buttons = [
            {
              yes: "Gelesen",
              op: "inbox.clear",
              input: { id: item.id, action: "slack" },
              label: "Gelesen",
            },
          ];
          break;
        }
      }
    }
  }
  const slackUser = await slackUserFor(db, client, config, recipient);
  if (!slackUser) return true;
  // Post and recover in the DM channel itself; history does not take a user id.
  const channel = await client.openDm(slackUser);

  const key = job.id;
  // Buttons are created once per job, so a retried job reuses them.
  let state = job.state as {
    actions?: string[];
    group?: string;
    replyCard?: boolean;
    numberedOptions?: boolean;
  } | null;
  if (!state?.actions) {
    const actions: string[] = [];
    const meta = itemId && !requestId ? { inboxItem: itemId } : null;
    for (const button of buttons)
      actions.push(
        (
          await createAction(db, {
            kind: "inbox",
            actorId: recipient.id,
            op: button.op,
            input: button.input,
            declineOp: button.declineOp,
            declineInput: button.declineInput,
            label: button.label,
            meta,
          })
        ).id,
      );
    const group = crypto.randomUUID();
    if (multiple) {
      const action = await createAction(db, {
        kind: "inbox",
        actorId: recipient.id,
        op: requestId ? "request.answer" : "task.answer",
        input: { id: requestId ?? task?.num },
        label: "Auswahl gesendet",
        meta: { ...meta, group, options: multiple },
      });
      actions.push(action.id);
    }
    for (const [index, option] of options.entries())
      actions.push(
        (
          await createAction(db, {
            kind: "inbox",
            actorId: recipient.id,
            op: handoffDecisions.length
              ? "request.decide"
              : requestId
                ? "request.answer"
                : "task.answer",
            input: handoffDecisions.length
              ? { id: requestId, decision: handoffDecisions[index] }
              : requestId
                ? { id: requestId, reply: option }
                : { id: task?.num, answer: option },
            label: handoffDecisions.length ? option : `Antwort: ${option}`,
            meta: { ...meta, group },
          })
        ).id,
      );
    state = { actions, group, replyCard, numberedOptions };
    await db
      .update(schema.slackJob)
      .set({ state })
      .where(eq(schema.slackJob.id, job.id));
  }
  const ids = state.actions ?? [];
  const optionLanguage = recoveryRunId
    ? await languageOfActor(db, recipient)
    : "en";
  const optionLabel = (value: string, index: number) => {
    const label = requestOptionLabel(recoveryRunId, value, optionLanguage);
    return (state?.numberedOptions ? `${index + 1}. ${label}` : label).slice(
      0,
      75,
    );
  };
  const blocks: Block[] = [];
  if (buttons.length) {
    const button = buttons[0];
    blocks.push(
      ...actionRow(
        ids[0],
        lines.join("\n"),
        button.yes,
        button.no,
        button.style,
      ),
    );
  } else {
    blocks.push({
      type: "section",
      text: { type: "mrkdwn", text: lines.join("\n") },
    });
    for (const section of requestSections)
      blocks.push({
        type: "section",
        expand: true,
        text: { type: "mrkdwn", text: section },
      });
    if (threadHint)
      blocks.push({
        ...context(t(await languageOfActor(db, recipient), threadHint)),
        block_id: "zack:thread-help",
      });
    if (multiple)
      blocks.push({
        type: "actions",
        block_id: `act:${state.group}`,
        elements: [
          {
            type: "checkboxes",
            action_id: "zack:choices",
            options: multiple.map((value, index) => ({
              text: { type: "plain_text", text: optionLabel(value, index) },
              value,
            })),
          },
          {
            type: "button",
            action_id: "zack:submit-choices",
            text: { type: "plain_text", text: "Auswahl senden" },
            value: ids[0],
          },
        ],
      });
    if (options.length)
      blocks.push({
        type: "actions",
        block_id: `act:${state.group}`,
        elements: options.map((option, index) => ({
          type: "button",
          text: { type: "plain_text", text: optionLabel(option, index) },
          action_id: index ? `zack:yes:${index}` : "zack:yes",
          value: ids[index],
        })),
      });
  }
  if (task?.body)
    blocks.splice(1, 0, context(escapeSlack(task.body.slice(0, 200))));
  await postOnce(db, client, key, {
    channel,
    text: [lines[0], ...requestSections.slice(0, 2)]
      .join("\n")
      .replace(/\*/g, ""),
    blocks,
  });
  return true;
}

function localParts(now: Date) {
  const parts = Object.fromEntries(
    new Intl.DateTimeFormat("en-CA", {
      timeZone: tz(),
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      hourCycle: "h23",
      weekday: "short",
    })
      .formatToParts(now)
      .map((part) => [part.type, part.value]),
  );
  return {
    date: `${parts.year}-${parts.month}-${parts.day}`,
    hour: Number(parts.hour),
    weekend: parts.weekday === "Sat" || parts.weekday === "Sun",
  };
}

/** Morning digest: queued once per person and day, weekdays from 8 to 11. */
export async function scanDigests(runtime: Runtime, now = new Date()) {
  const local = localParts(now);
  if (local.weekend || local.hour < 8 || local.hour > 11) return;
  await runtime.db.execute(sql`
    insert into ${schema.slackJob} (id, payload)
    select 'digest:' || m.actor_id || ':' || ${local.date},
           jsonb_build_object('kind', 'digest', 'actor', m.actor_id, 'date', ${local.date}::text)
    from ${schema.slackMember} m
    where m.digest
    on conflict do nothing`);
}

type TaskCard = {
  num: number;
  title: string;
  status: string;
  priority: string;
  blocker?: string | null;
};
type InboxCard = {
  kind: string;
  task: number | null;
  title: string | null;
  requestId: string | null;
  from?: string | null;
  card: string;
  role: "blocker" | "record";
};
const inboxLabel: Record<string, string> = {
  request: "Frage",
  time_submitted: "Stundenzettel",
  experiment_due: "Experiment",
  idea_revisit: "Idee",
  idea_draft: "Idee",
  idea_suggestion: "Vorschlag",
  assigned: "neu",
  draft: "Entwurf",
  expiry: "läuft ab",
  answer: "Frage",
  approval: "Freigabe",
  suggestion: "Vorschlag",
  mention: "erwähnt",
  memory_digest: "Wiki",
};

export async function today(runtime: Runtime, actor: Actor) {
  const ctx = {
    ...runtime,
    actor,
    via: "slack" as const,
    now: new Date(),
    readonly: true,
  };
  const [tasks, inbox] = await Promise.all([
    invokeOp(ctx, "task.list", {
      mine: true,
      statuses: ["doing", "todo"],
      limit: 15,
    }) as Promise<TaskCard[]>,
    // The same listing as the web Inbox, so the digest counts its pile.
    invokeOp(ctx, "inbox.list", {
      includeAllKinds: true,
    }) as Promise<InboxCard[]>,
  ]);
  return { tasks, inbox };
}

export function todayBlocks(
  config: SlackConfig,
  { tasks, inbox }: Awaited<ReturnType<typeof today>>,
) {
  const blocks: Block[] = [];
  const taskLines = tasks.map(
    (task) =>
      `• ${mrkdwnTask(config, task)}${task.status === "doing" ? " · in Arbeit" : ""}${task.priority === "high" ? " · hoch" : ""}${task.blocker ? " · blockiert" : ""}`,
  );
  blocks.push({
    type: "section",
    text: {
      type: "mrkdwn",
      text: tasks.length
        ? `*Heute (${tasks.length})*\n${taskLines.join("\n")}`
        : "*Heute*\nNichts auf deiner Liste.",
    },
  });
  // The cards in the person's pile (inbox-cards.ts), one line each.
  const waiting = waitingCards(inbox);
  blocks.push({
    type: "section",
    text: {
      type: "mrkdwn",
      text: waiting.length
        ? `*Wartet auf dich (${waitingCount(inbox)})*\n${waiting
            .slice(0, 8)
            .map(({ rows }) => {
              const [item] = rows;
              // A burst of drafts is one line for the whole batch.
              if (isBurstCard(item.card))
                return `• ${rows.length} Entwürfe von @${item.from}: <${config.appUrl}/inbox|im Posteingang durchsehen>`;
              const label = inboxLabel[item.kind] ?? item.kind;
              const title = escapeSlack(item.title ?? label);
              if (item.task != null)
                return `• ${label}: ${mrkdwnTask(config, { num: item.task, title: item.title ?? "" })}`;
              if (item.requestId)
                return `• ${label}: <${config.appUrl}/inbox?r=${item.requestId}|${title}>`;
              return `• ${label}: <${config.appUrl}/inbox|${title}>`;
            })
            .join("\n")}`
        : "*Posteingang*\nLeer.",
    },
  });
  return blocks;
}

export async function runDigest(
  runtime: Runtime,
  config: SlackConfig,
  job: Job,
  payload: Record<string, unknown>,
) {
  const actor = await actorById(runtime, String(payload.actor));
  if (actor?.kind !== "human" || actor.disabledAt) return true;
  const client = slackClient(config);
  const slackUser = await slackUserFor(runtime.db, client, config, actor);
  if (!slackUser) return true;
  const channel = await client.openDm(slackUser);
  const data = await today(runtime, actor);
  await postOnce(runtime.db, client, job.id, {
    channel,
    text: `Heute ${data.tasks.length} Aufgaben, ${waitingCount(data.inbox)} im Posteingang.`,
    blocks: [
      ...todayBlocks(config, data),
      {
        type: "actions",
        elements: [
          {
            type: "button",
            text: { type: "plain_text", text: "Zack öffnen" },
            url: config.appUrl,
            action_id: "zack:open",
          },
        ],
      },
    ],
  });
  return true;
}

export async function publishHome(
  runtime: Runtime,
  config: SlackConfig,
  team: string,
  user: string,
) {
  const client = slackClient(config);
  const lookup = createUserLookup(runtime.db, client, config, team);
  const { actor } = await lookup(user);
  if (!actor) {
    await client.publishHome(user, [
      { type: "section", text: { type: "mrkdwn", text: unmappedHint } },
    ]);
    return true;
  }
  const [member] = await runtime.db
    .select()
    .from(schema.slackMember)
    .where(eq(schema.slackMember.actorId, actor.id));
  const data = await today(runtime, actor);
  await client.publishHome(user, [
    ...todayBlocks(config, data),
    {
      type: "actions",
      elements: [
        {
          type: "button",
          text: { type: "plain_text", text: "Zack öffnen" },
          url: config.appUrl,
          action_id: "zack:open",
        },
        {
          type: "button",
          text: {
            type: "plain_text",
            text: member?.digest
              ? "Morgen-Übersicht aus"
              : "Morgen-Übersicht an",
          },
          action_id: "zack:digest",
          value: "toggle",
        },
        {
          type: "button",
          text: { type: "plain_text", text: "Aktualisieren" },
          action_id: "zack:home",
          value: "refresh",
        },
      ],
    },
    context(
      "Schreib mir eine Direktnachricht oder erwähne @Zack in einem Thread. Was ich selbst ableite, kommt als Entwurf mit Buttons.",
    ),
  ]);
  return true;
}

/** Compact cards for shared Zack links, only for people mapped to Zack. */
export async function runUnfurl(
  runtime: Runtime,
  config: SlackConfig,
  payload: Record<string, unknown>,
) {
  const client = slackClient(config);
  const lookup = createUserLookup(
    runtime.db,
    client,
    config,
    String(payload.team),
  );
  const { actor } = await lookup(String(payload.user));
  if (!actor) return true;
  const ctx = {
    ...runtime,
    actor,
    via: "slack" as const,
    now: new Date(),
    readonly: true,
  };
  const host = new URL(config.appUrl).host;
  const unfurls: Record<string, { blocks: Block[] }> = {};
  for (const link of (payload.links as string[]).slice(0, 5)) {
    const url = URL.parse(link);
    if (!url || url.host !== host) continue;
    const num = Number(url.searchParams.get("t"));
    const wiki = /^\/wiki\/([^/]+)$/.exec(url.pathname)?.[1];
    try {
      if (Number.isInteger(num) && num > 0) {
        const task = (await invokeOp(ctx, "task.get", { id: num })) as {
          num: number;
          title: string;
          status: string;
          assignee: string | null;
          project: string | null;
          priority: string;
          weight: string;
          blocker: string | null;
          body: string | null;
        };
        const facts = [
          statusName[task.status] ?? task.status,
          task.assignee ? `@${task.assignee}` : "offen",
          task.project,
          task.priority === "high" ? "hoch" : null,
          task.weight === "big" ? "groß" : null,
        ].filter(Boolean);
        unfurls[link] = {
          blocks: [
            {
              type: "section",
              text: {
                type: "mrkdwn",
                text: `*<${taskUrl(config, task.num)}|Z-${task.num}> ${escapeSlack(task.title)}*\n${facts.join(" · ")}${task.blocker ? `\nBlockiert: ${escapeSlack(task.blocker)}` : ""}`,
              },
            },
          ],
        };
      } else if (wiki) {
        const doc = (await invokeOp(ctx, "doc.get", {
          slug: decodeURIComponent(wiki),
        })) as { slug: string; title: string; bodyMd: string };
        const preview = doc.bodyMd
          .replace(/```[\s\S]*?```/g, "")
          .replace(/[#>*_`[\]]/g, "")
          .replace(/\s+/g, " ")
          .trim()
          .slice(0, 200);
        unfurls[link] = {
          blocks: [
            {
              type: "section",
              text: {
                type: "mrkdwn",
                text: `*<${docUrl(config, doc.slug)}|${escapeSlack(doc.title)}>*\n${escapeSlack(preview)}`,
              },
            },
          ],
        };
      }
    } catch {
      // Unknown task or page: leave the link as it is.
    }
  }
  if (!Object.keys(unfurls).length) return true;
  await once(
    runtime.db,
    `unfurl:${payload.channel}:${payload.ts}`,
    String(payload.channel),
    () => client.unfurl(String(payload.channel), String(payload.ts), unfurls),
  );
  return true;
}
