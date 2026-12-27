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
  passage: z.string().min(6).max(5000),
  kind: z.enum(["password", "token", "key", "other"]),
});
export type Secret = z.output<typeof secret>;

const kindKeys = {
  password: "serverInbox.secretPassword",
  token: "serverInbox.secretToken",
  key: "serverInbox.secretKey",
  other: "serverInbox.secretOther",
} as const;

/** Only a key block is long. Anything else that long is text, not a secret. */
export const secretProblem = (text: string, { passage }: Secret) =>
  !text.includes(passage)
    ? ".passage must be copied exactly from text."
    : passage.length > 300 && !passage.startsWith("-----BEGIN")
      ? ".passage must be only the secret itself."
      : undefined;

const mask = (kind: Secret["kind"]) =>
  `[${kind === "other" ? "secret" : kind} removed]`;
/** How a value stands inside JSON, in JavaScript and in Postgres alike. */
const inJson = (value: string) => JSON.stringify(value).slice(1, -1);
/** One secret can hold another: the longer goes first. */
const ordered = (secrets: Secret[]) =>
  secrets.toSorted((a, b) => b.passage.length - a.passage.length);

export function hide(text: string, secrets: Secret[]) {
  return ordered(secrets).reduce(
    (rest, { passage, kind }) => rest.replaceAll(passage, () => mask(kind)),
    text,
  );
}
const hideIn = <T>(value: T, secrets: Secret[]): T =>
  JSON.parse(
    hide(
      JSON.stringify(value),
      secrets.map((one) => ({ ...one, passage: inJson(one.passage) })),
    ),
  );

/** Every state of the source its history kept, without the values. */
async function hideInHistory(db: Db, id: string, secrets: Secret[]) {
  const without = (column: unknown, json: boolean) =>
    ordered(secrets).reduce(
      (rest, { passage, kind }) =>
        sql`replace(${rest}, ${json ? inJson(passage) : passage}, ${mask(kind)})`,
      json ? sql`${column}::text` : sql`${column}`,
    );
  const e = s.event;
  await db
    .update(e)
    .set({
      before: sql`(${without(e.before, true)})::jsonb`,
      after: sql`(${without(e.after, true)})::jsonb`,
      changes: sql`(${without(e.changes, true)})::jsonb`,
      summary: without(e.summary, false),
    })
    .where(
      or(
        and(eq(e.entity, "source"), eq(e.entityId, id)),
        // Both times come from the app's clock; the entry's created_at does not.
        sql`(${e.at} >= (select created_at from source where id = ${id})
          and ${e.changes} @> ${JSON.stringify([{ entity: "source", id }])}::jsonb)`,
      ),
    );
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
      meta: hideIn(source.meta, secrets),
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
