import { and, eq, isNull } from "drizzle-orm";
import { z } from "zod";
import { asServer, readAs } from "./acl/identity.ts";
import * as s from "./db/schema.ts";
import * as ours from "./db/schema-ours.ts";
import type { OpError } from "./errors.ts";
import { renderRequestCopy, renderSshApproval } from "./inbox-copy.ts";
import { languageOfActor } from "./language.ts";
import {
  isLineCredential,
  type LineContext,
  LineError,
  type LineReason,
  type Linked,
  lineSettings,
} from "./line.ts";
import { countWaitingInbox } from "./ops/collaboration.ts";
import type { OpContext } from "./ops/define.ts";
import { callOp, normalizeOpError, type OpOutput } from "./ops/index.ts";
import { dayAt } from "./time/calendar.ts";

/** The Telegram line (line.ts): a member's cards and day, through operations. */

/**
 * The member's own rights, held to what a bot token for the inbox may do
 * (acl/tokens.ts): no keys, no credentials, only what is open. History names
 * "Telegram" beside every change. A write ends with the link and the
 * credential, checked under the write lock.
 */
const asMember = (
  ctx: LineContext,
  { link, member }: Linked,
  credential?: string,
): OpContext => ({
  ...ctx,
  actor: member,
  via: "api",
  clock: () => new Date(),
  tokenLimit: {
    name: "Telegram",
    only: "inbox",
    expiresAt: new Date(+ctx.now + 86_400_000).toISOString(),
  },
  revalidateCredential: (db) =>
    asServer(db, async () => {
      if (credential && !(await isLineCredential(db, credential))) return null;
      const [row] = await db
        .select({ member: s.actor })
        .from(ours.telegramLink)
        .innerJoin(s.actor, eq(s.actor.id, ours.telegramLink.actorId))
        .where(
          and(
            eq(ours.telegramLink.id, link.id),
            eq(ours.telegramLink.kind, "private"),
            isNull(s.actor.disabledAt),
            isNull(s.actor.removedAt),
          ),
        );
      return row?.member ?? null;
    }),
});

/** What waits for the member: rows, their open requests, page suggestions. */
export async function lineCards(ctx: LineContext, linked: Linked) {
  const me = asMember(ctx, linked);
  const rows: OpOutput<"inbox.list"> = [];
  for (let cursor: string | undefined; ; ) {
    const page = await callOp(me, "inbox.list", {
      includeAllKinds: true,
      includeSnoozed: true,
      limit: 200,
      ...(cursor && { cursor }),
    });
    rows.push(...page);
    const last = page.at(-1);
    if (!last?.hasMore || last.card === cursor) break;
    cursor = last.card;
  }
  const waiting = rows.filter(
    (row) =>
      row.role === "blocker" &&
      !(row.snoozedUntil && Date.parse(row.snoozedUntil) > +ctx.now),
  );
  const wanted = new Set(
    waiting.flatMap(({ requestId }) => (requestId ? [requestId] : [])),
  );
  const list = async (input: { id?: string; limit?: number }) =>
    (await callOp(me, "request.list", { ...input, open: true })).requests;
  const requests = wanted.size ? await list({ limit: 50 }) : [];
  for (const id of wanted)
    if (!requests.some((request) => request.id === id))
      requests.push(...(await gone(() => list({ id }), [])));
  const pages = [];
  for (const { meta } of waiting)
    if (meta?.kind === "doc_suggestions") {
      const doc = String(meta.doc);
      const page = await gone(
        () => callOp(me, "suggestion.preview", { doc }),
        null,
      );
      if (page) pages.push(page);
    }
  // Zack's own sentences are stored in English; its inbox words them the same way.
  const language = await languageOfActor(ctx.db, linked.member);
  return {
    rows,
    requests: requests
      .filter(({ id }) => wanted.has(id))
      .map((request) =>
        renderSshApproval(renderRequestCopy(request, language), language),
      ),
    pages,
  };
}
/** A card can be settled between two reads. */
async function gone<T>(read: () => Promise<T>, otherwise: T) {
  try {
    return await read();
  } catch (error) {
    if (normalizeOpError(error).code === "internal") throw error;
    return otherwise;
  }
}

export const pressInput = z.object({
  op: z.enum([
    "request.answer",
    "inbox.clear",
    "suggestion.apply",
    "suggestion.dismiss",
  ]),
  input: z.record(z.string(), z.unknown()),
});
const refusals: Partial<Record<OpError["code"], LineReason>> = {
  unauthorized: "not_linked",
  forbidden: "refused",
  area_disabled: "refused",
  not_found: "settled",
  conflict: "settled",
  validation: "input",
};
export async function pressCard(
  ctx: LineContext,
  linked: Linked,
  { op, input }: z.output<typeof pressInput>,
  credential: string,
) {
  try {
    return await callOp(asMember(ctx, linked, credential), op, input as never);
  } catch (error) {
    const { code, message, hint } = normalizeOpError(error, op);
    const reason = refusals[code];
    if (reason) throw new LineError(reason, message, hint);
    throw error;
  }
}

const mostTasks = 50;
/** The member's day: their open tasks up to today, and how much waits. */
export async function lineToday(ctx: LineContext, linked: Linked) {
  // Tasks are not the inbox's, so this one read has the member's full sight.
  const me = { ...asMember(ctx, linked), tokenLimit: undefined };
  const { timeZone } = await lineSettings(ctx.db, linked);
  const day = dayAt(ctx.now, timeZone);
  const open = await callOp(me, "task.list", {
    mine: true,
    statuses: ["backlog", "todo", "doing"],
    sort: "due",
    limit: 500,
  });
  const upTo = (date: string | null) => !!date && date <= day;
  const tasks = open
    .filter(
      (task) =>
        task.status === "doing" || upTo(task.plannedOn) || upTo(task.dueOn),
    )
    .map(({ num, key, title, status, plannedOn, dueOn, project }) => ({
      num,
      key,
      title,
      status,
      plannedOn,
      dueOn,
      overdue: !!dueOn && dueOn < day,
      project,
    }));
  const waiting = await readAs(me, (db) => countWaitingInbox({ ...me, db }));
  return {
    day,
    timeZone,
    tasks: tasks.slice(0, mostTasks),
    more: Math.max(0, tasks.length - mostTasks),
    waiting,
  };
}
