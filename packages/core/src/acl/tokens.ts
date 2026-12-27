import { inArray, sql } from "drizzle-orm";
import { z } from "zod";
import { type Db, resultRows } from "../db/index.ts";
import type * as s from "../db/schema.ts";
import * as ours from "../db/schema-ours.ts";
import { forbidden, found, OpError, validation } from "../errors.ts";
import type { Actor, OpContext } from "../ops/define.ts";
import { taskNum } from "../task-keys.ts";
import { asServer, readAs } from "./identity.ts";

/**
 * A person's token for a small bot on some server. It may do what its preset
 * names and nothing else, and it ends by itself. Whoever steals it gets one
 * person's open inbox, not the workspace.
 */
const presets: Record<string, ReadonlySet<string>> = {
  inbox: new Set([
    "me",
    "inbox.list",
    "inbox.clear",
    "request.list",
    "request.answer",
    // What a suggestion on a page would change, before a yes or no.
    "suggestion.preview",
    "suggestion.apply",
    "suggestion.dismiss",
    "task.get",
    "doc.get",
  ]),
};
export type TokenLimit = { name: string; only: "inbox"; expiresAt: string };

export const tokenOnly = z
  .enum(["inbox"])
  .optional()
  .describe("A limited token: read and answer my inbox, nothing else.");
export const tokenDays = z
  .number()
  .int()
  .min(1)
  .max(365)
  .optional()
  .describe("Limited token: days until it ends (default 90).");
const defaultDays = 90;
/**
 * One more than an ordinary token has, so it is one character longer. A server
 * from before limited tokens refuses that length instead of giving it all
 * rights, and one whose limit is gone from the database is refused too.
 */
export const limitedBytes = 33;
const ordinaryLength = "zk_".length + 43;

function refuse(what: string): never {
  throw new OpError(
    "forbidden",
    `This token only covers the inbox of its person, not ${what}.`,
    "Open Zack in the browser for this, or use another token.",
  );
}

/**
 * The limit of a token found at sign-in: undefined for an ordinary one, null
 * for one that has ended. A place that does not say it checks the limit
 * itself (`accepts`) refuses the token, so a new route is closed to it.
 */
export function limitOf(
  token: string,
  name: string,
  row: typeof ours.tokenLimit.$inferSelect | null,
  now: Date,
  accepts: boolean,
): TokenLimit | null | undefined {
  if (!row) return token.length === ordinaryLength ? undefined : null;
  if (Date.parse(row.expiresAt) <= +now) return null;
  if (!accepts) refuse("this address");
  return {
    name,
    only: row.allowed as TokenLimit["only"],
    expiresAt: new Date(row.expiresAt).toISOString(),
  };
}

/** Text a record may be named by; a NUL character fails in the database. */
const plain = (value: unknown) =>
  typeof value === "string" && !value.includes("\0") ? value : "";
/** `request.list` takes no other field: `task` tells which numbers exist. */
const listFields = new Set(["open", "id", "before", "limit"]);

/** Next to `requireAccess`: whether a limited token may make this call. */
export async function requireTokenLimit(
  ctx: OpContext,
  name: string,
  input: unknown,
) {
  if (!ctx.tokenLimit) return;
  // A preset this version does not know allows nothing.
  if (!presets[ctx.tokenLimit.only]?.has(name)) refuse(name);
  const given = Object(input) as Record<string, unknown>;
  // What was put away or answered is no longer its business.
  if (name === "inbox.list" && (given.cleared ?? false) !== false)
    refuse("what was cleared from it");
  if (name === "request.list") {
    if (given.open !== true) refuse("requests that are not open");
    if (Object.keys(given).some((key) => !listFields.has(key)))
      refuse("other lists of requests: only open, id, before and limit");
  }
  if (name === "request.answer") {
    if (given.credential !== undefined || given.approvedKeys !== undefined)
      refuse("credentials or keys");
    if (given.verdict !== "yes") return;
    // A plain yes to a key review releases every key on it.
    const [row] = resultRows<{ secret: boolean }>(
      await readAs(ctx, (db) =>
        db.execute(
          sql`select coalesce(approval ? 'resource' or approval ? 'review', false) as secret from request where id::text = ${plain(given.id).toLowerCase()}`,
        ),
      ),
    );
    if (found(row, "Request").secret) refuse("credentials or keys");
  }
  // Task numbers and page names can be guessed: only what the inbox shows.
  if (
    (name === "task.get" && !(await inInbox(ctx, given.id, undefined))) ||
    (name === "doc.get" && !(await inInbox(ctx, undefined, given.slug))) ||
    (name === "suggestion.preview" &&
      !(await inInbox(ctx, undefined, given.doc, true)))
  )
    refuse("this record: it is not in the inbox now");
}

/** `suggested`: only a card about suggestions on the page counts. */
async function inInbox(
  ctx: OpContext,
  task: unknown,
  page: unknown,
  suggested = false,
) {
  const num =
    task == null
      ? null
      : await readAs(ctx, (db) =>
          taskNum(db, typeof task === "number" ? String(task) : plain(task)),
        );
  const slug = plain(page) || null;
  const [row] = resultRows<{ open: boolean }>(
    await readAs(ctx, (db) =>
      db.execute(sql`select exists (
        select 1 from inbox_item i
          left join request r on r.id = i.request_id
          left join task t on t.id in (i.task_id, r.task_id)
          left join memory_digest d on d.id = i.memory_digest_id
        where i.actor_id = ${ctx.actor.id} and i.cleared_at is null and (
          t.num = ${num}::bigint
          or exists (select 1 from doc p where p.id::text = i.meta->>'docId' and p.slug = ${slug}::text)
            and (not ${suggested}::boolean or i.meta->>'kind' = 'doc_suggestions')
          or exists (select 1 from jsonb_array_elements(d.lines) line
            where line->>'kind' in ('stale_doc', 'doc_suggestion', 'doc_draft', 'fact_flag') and line->>'ref' = ${slug}::text
              and (not ${suggested}::boolean or line->>'kind' = 'doc_suggestion')))
      ) as open`),
    ),
  );
  return row?.open === true;
}

/** What `me` tells such a token: who, which preset, until when. */
export const limitedMe = (actor: Actor, { only, expiresAt }: TokenLimit) => ({
  id: actor.id,
  handle: actor.handle,
  name: actor.name,
  token: { only, expiresAt },
});

/** Stores the limit of a token just made, in the same transaction. */
export async function limitToken(
  ctx: OpContext,
  owner: Actor,
  tokenId: string,
  { only, days }: { only?: TokenLimit["only"]; days?: number },
) {
  if (!only) {
    if (days !== undefined)
      validation("days: Only a limited token has an end. Add only.");
    return {};
  }
  // Only the person asked can answer, so an agent's token would be of no use.
  if (owner.id !== ctx.actor.id)
    forbidden("You can make a limited token only for yourself.");
  const expiresAt = new Date(
    +ctx.now + (days ?? defaultDays) * 86_400_000,
  ).toISOString();
  await asServer(ctx.db, () =>
    ctx.db
      .insert(ours.tokenLimit)
      .values({ tokenId, allowed: only, expiresAt }),
  );
  return { only, expiresAt };
}

/** Tokens as listed, each with its limit. */
export async function withLimits<T extends { id: string }>(db: Db, rows: T[]) {
  const limits = rows.length
    ? await asServer(db, () =>
        db
          .select()
          .from(ours.tokenLimit)
          .where(
            inArray(
              ours.tokenLimit.tokenId,
              rows.map(({ id }) => id),
            ),
          ),
      )
    : [];
  const byId = new Map(limits.map((limit) => [limit.tokenId, limit]));
  return rows.map((row) => {
    const limit = byId.get(row.id);
    return {
      ...row,
      only: limit ? (limit.allowed as TokenLimit["only"]) : null,
      expiresAt: limit ? new Date(limit.expiresAt).toISOString() : null,
    };
  });
}

/** For the history: when the limited tokens made in these entries end. */
export async function tokenEnds(
  db: Db,
  events: { op: string; entityId: string }[],
) {
  const made = await withLimits(
    db,
    events
      .filter(({ op }) => op === "token.create")
      .map(({ entityId }) => ({ id: entityId })),
  );
  const ends = new Map(made.map(({ id, expiresAt }) => [id, expiresAt]));
  return ({
    op,
    entityId,
  }: (typeof events)[number]): {
    tokenEnds?: string;
  } => {
    const end = op === "token.create" && ends.get(entityId);
    return end ? { tokenEnds: end } : {};
  };
}

/** Marks history entries as made through a limited token. */
export async function markToken(
  db: Db,
  limit: TokenLimit | undefined,
  events: string[],
) {
  if (limit && events.length)
    await db.execute(
      sql`update event set changes = jsonb_set(changes, '{0,token}', to_jsonb(${limit.name}::text)) where id in (${sql.join(
        events.map((id) => sql`${id}::uuid`),
        sql`, `,
      )}) and jsonb_array_length(changes) > 0`,
    );
}
/** The name of that token, for whoever reads the entry. */
export function throughToken(changes: s.Change[]): { through?: string } {
  const [first] = changes as (s.Change & { token?: string })[];
  return first?.token ? { through: first.token } : {};
}
