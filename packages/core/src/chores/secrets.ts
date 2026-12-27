import { t } from "@zack/i18n";
import { and, eq, isNull, or, sql } from "drizzle-orm";
import { z } from "zod";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { Audit } from "../events.ts";
import { languageOfActor } from "../language.ts";
import type { Actor } from "../ops/define.ts";

// The second net for secrets in a stored source: whoever files it names the
// exact passage, and the server takes it out of that source, its history and
// what is about to be filed. The value goes nowhere else.

export const secret = z.strictObject({
  passage: z.string().min(1).max(5000),
  kind: z.enum(["password", "token", "key", "other"]),
});
export type Secret = z.output<typeof secret>;

const kindKeys = {
  password: "serverInbox.secretPassword",
  token: "serverInbox.secretToken",
  key: "serverInbox.secretKey",
  other: "serverInbox.secretOther",
} as const;

const mask = (kind: Secret["kind"]) =>
  `[${kind === "other" ? "secret" : kind} removed]`;
const word = /[\p{L}\p{N}_]/u;
const joined = (a = "", b = "") => word.test(a) && word.test(b);

/** One secret can hold another: the longer goes first. A short one, like a
 * door code, goes only as a word of its own: the same characters inside a
 * longer number or word are something else. */
export const hide = (text: string, secrets: Secret[]) =>
  secrets
    .toSorted((a, b) => b.passage.length - a.passage.length)
    .reduce(
      (rest, { passage, kind }) =>
        rest.replaceAll(passage, (found, at: number) =>
          passage.length < 6 &&
          (joined(rest[at - 1], passage[0]) ||
            joined(passage.at(-1), rest[at + passage.length]))
            ? found
            : mask(kind),
        ),
      text,
    );

/** Only a key block is long. Anything else that long is text, not a secret. */
export const secretProblem = (text: string, one: Secret) =>
  !text.includes(one.passage)
    ? ".passage must be copied exactly from text."
    : one.passage.trim().length < 3
      ? ".passage is too short for a secret. Leave it out."
      : hide(text, [one]) === text
        ? ".passage must be the whole value, with every character attached to it."
        : one.passage.length > 300 && !one.passage.startsWith("-----BEGIN")
          ? ".passage must be only the secret itself."
          : undefined;

/** Values the server wrote itself: a day, an id or where a chat came from. A
 * code like 2026 inside one of them is not the secret. */
const own =
  /^(\d{4}-\d\d-\d\d([T ][\d:.]+(Z|[+-][\d:]+)?)?|[\da-f]{8}(-[\da-f]{4}){3}-[\da-f]{12}|fast-save)$/;

/** Works on the values, so what JSON writes around them stays whole. Names of
 * fields and numbers are the saver's own words only inside `meta`. */
function hideIn<T>(value: T, secrets: Secret[], meta?: boolean): T;
function hideIn(value: unknown, secrets: Secret[], meta = false): unknown {
  if (typeof value === "string")
    return hide(
      value,
      own.test(value) ? secrets.filter((x) => x.passage === value) : secrets,
    );
  if (typeof value === "number" && meta) {
    const text = hide(String(value), secrets);
    return text === String(value) ? value : text;
  }
  if (Array.isArray(value))
    return value.map((item) => hideIn(item, secrets, meta));
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [
      meta ? hide(key, secrets) : key,
      // How far the source had come is no word of its saver either.
      !meta && key === "status"
        ? item
        : hideIn(item, secrets, meta || key === "meta"),
    ]),
  );
}

/** Every state of the source its history kept, without the values. */
async function hideInHistory(db: Db, id: string, secrets: Secret[]) {
  const e = s.event;
  const rows = await db
    .select({
      id: e.id,
      before: e.before,
      after: e.after,
      changes: e.changes,
      summary: e.summary,
    })
    .from(e)
    .where(
      or(
        and(eq(e.entity, "source"), eq(e.entityId, id)),
        // Both times come from the app's clock; the entry's created_at does not.
        sql`(${e.at} >= (select created_at from source where id = ${id})
          and ${e.changes} @> ${JSON.stringify([{ entity: "source", id }])}::jsonb)`,
      ),
    );
  for (const row of rows)
    await db
      .update(e)
      .set({
        before: hideIn(row.before, secrets),
        after: hideIn(row.after, secrets),
        changes: row.changes.map((change) => ({
          ...change,
          before: hideIn(change.before, secrets),
          after: hideIn(change.after, secrets),
        })),
        summary: hide(row.summary, secrets),
      })
      .where(eq(e.id, row.id));
}

/** One card per source: more finds join it while it is unread. */
async function tell(
  db: Db,
  audit: Audit,
  person: string,
  source: { id: string; title: string },
  found: Secret["kind"][],
) {
  const item = s.inboxItem;
  const [open] = await db
    .select()
    .from(item)
    .where(
      and(
        eq(item.actorId, person),
        eq(item.action, "source-secrets"),
        isNull(item.clearedAt),
        sql`${item.meta}->>'source' = ${source.id}`,
      ),
    );
  const before = (open?.meta?.kinds ?? []) as Secret["kind"][];
  const kinds = [...new Set([...before, ...found])];
  const language = await languageOfActor(db, person);
  const values = {
    title: t(language, "serverInbox.sourceSecrets", {
      kinds: kinds.map((kind) => t(language, kindKeys[kind])).join(", "),
      title: source.title,
      source: `source:${source.id}`,
    }),
    meta: { kind: "source_secrets", source: source.id, kinds },
  };
  if (open) await audit.update("inbox_item", open, values);
  else
    await audit.insert("inbox_item", {
      actorId: person,
      kind: "notice",
      action: "source-secrets",
      ...values,
    });
}

/** Takes the named passages out of this one source, for good. */
export async function maskSource(
  db: Db,
  actor: Actor,
  person: string,
  source: typeof s.source.$inferSelect,
  secrets: Secret[],
  now: Date,
): Promise<string> {
  if (!secrets.length) return source.text;
  const [masked] = await db
    .update(s.source)
    .set({
      title: hide(source.title, secrets),
      text: hide(source.text, secrets),
      meta: hideIn(source.meta, secrets, true),
    })
    .where(eq(s.source.id, source.id))
    .returning();
  await hideInHistory(db, source.id, secrets);
  // Written only now, so neither side of this entry holds a value.
  const audit = new Audit(db, {
    actorId: actor.id,
    via: "cli",
    op: "source.mask",
    at: now.toISOString(),
  });
  const removed = Number(source.meta?.secretsRemoved ?? 0) + secrets.length;
  await audit.update("source", masked, {
    meta: { ...masked.meta, secretsRemoved: removed },
  });
  await audit.flush(`Removed ${secrets.length} secrets from a stored source.`);
  const card = audit.sibling();
  card.restrictTo([person]);
  await tell(
    db,
    card,
    person,
    masked,
    secrets.map(({ kind }) => kind),
  );
  await card.flush("Told the person about secrets in a stored source.");
  return masked.text;
}
