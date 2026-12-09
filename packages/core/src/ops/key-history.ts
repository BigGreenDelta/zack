import { inArray } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import { type Change, keyBundle, keyGroup } from "../db/schema.ts";

const keyEntities = new Set([
  "key_access",
  "key_version",
  "key_group",
  "key_bundle",
  "key_lease",
  "ssh_registration",
]);

/** Key records, and the Inbox cards they raise, are changed only through key operations. */
export function touchesKeys(changes: Change[]) {
  return changes.some(
    (c) =>
      keyEntities.has(c.entity) ||
      (c.entity === "request" &&
        [c.before, c.after].some((row) =>
          Boolean(
            (row?.approval as { resource?: string } | undefined)?.resource,
          ),
        )),
  );
}

const list = (value: unknown) =>
  Array.isArray(value) ? value.filter((v) => typeof v === "string") : [];
const text = (value: unknown) => (typeof value === "string" ? value : null);
const added = (before: unknown, after: unknown) =>
  list(after).filter((v) => !list(before).includes(v));

/** What a key event did, in names: which keys, which bundle, for whom, until when. Never values. */
export type KeyFacts = {
  names: string[];
  bundle: string | null;
  to: string | null;
  until: string | null;
  action: string | null;
  granted: string[];
  revoked: string[];
};

export async function keyFacts(
  db: Db,
  events: { changes: Change[] }[],
): Promise<(KeyFacts | null)[]> {
  const bundleIds = new Set<string>();
  const groupIds = new Set<string>();
  for (const { changes } of events)
    for (const c of changes) {
      const row = c.after ?? c.before;
      const id = text(row?.bundleId);
      if (id) bundleIds.add(id);
      if (c.entity === "key_bundle")
        for (const g of [...list(c.before?.groups), ...list(c.after?.groups)])
          groupIds.add(g);
    }
  const bundles = bundleIds.size
    ? await db
        .select({ id: keyBundle.id, name: keyBundle.name })
        .from(keyBundle)
        .where(inArray(keyBundle.id, [...bundleIds]))
    : [];
  const groups = groupIds.size
    ? await db
        .select({ id: keyGroup.id, name: keyGroup.name })
        .from(keyGroup)
        .where(inArray(keyGroup.id, [...groupIds]))
    : [];
  const group = (id: string) =>
    `group:${groups.find((g) => g.id === id)?.name ?? ""}`;
  return events.map(({ changes }) => {
    if (!touchesKeys(changes)) return null;
    const facts: KeyFacts = {
      names: [],
      bundle: null,
      to: null,
      until: null,
      action: null,
      granted: [],
      revoked: [],
    };
    const name = (n: string) => {
      if (!facts.names.includes(n)) facts.names.push(n);
    };
    for (const { entity, before, after } of changes) {
      const row = after ?? before ?? {};
      const bundle =
        bundles.find((b) => b.id === text(row.bundleId))?.name ?? null;
      facts.bundle ??= entity === "key_bundle" ? text(row.name) : bundle;
      if (entity === "key_version") name(String(row.name));
      if (entity === "key_access") {
        facts.action ??= text(row.action);
        for (const n of list(row.names)) name(n);
      }
      if (entity === "key_lease") {
        facts.to ??= text(row.requesterId);
        for (const n of list(after?.selected ?? before?.selected)) name(n);
        if (after?.expiresAt && !before?.expiresAt)
          facts.until = text(after.expiresAt);
      }
      if (entity === "key_bundle" && before && after) {
        for (const n of added(before.variables, after.variables)) name(n);
        for (const n of added(after.variables, before.variables)) name(n);
        facts.granted.push(
          ...added(before.standing, after.standing),
          ...added(before.roles, after.roles).map((r) => `role:${r}`),
          ...added(before.groups, after.groups).map(group),
        );
        facts.revoked.push(
          ...added(after.standing, before.standing),
          ...added(after.roles, before.roles).map((r) => `role:${r}`),
          ...added(after.groups, before.groups).map(group),
        );
      }
      if (entity === "request") {
        const review = (
          row.approval as { review?: { keys?: string[] } } | undefined
        )?.review;
        for (const n of list(after?.selections ?? review?.keys)) name(n);
      }
    }
    return facts;
  });
}
