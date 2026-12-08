import { and, desc, eq, gt, inArray, isNull, lte, or } from "drizzle-orm";
import { z } from "zod";
import {
  actor,
  keyBundle,
  keyGroup,
  keyLease,
  keyVersion,
} from "../db/schema.ts";
import { forbidden, found } from "../errors.ts";
import { defineOp, type RunContext } from "./define.ts";
import { recordId, slug } from "./fields.ts";
import {
  bundleOps,
  isPersonal,
  personOf,
  standing,
  visibleBundle,
} from "./key-bundles.ts";
import { fetchKeys } from "./key-pickup.ts";
import { ask, orderStatus } from "./key-reviews.ts";
import { sshOps } from "./key-ssh.ts";
import { valueOps } from "./key-values.ts";
import { notifyOwner } from "./requests.ts";

async function rotationReminder(
  ctx: RunContext,
  bundle: typeof keyBundle.$inferSelect,
  lease: typeof keyLease.$inferSelect,
) {
  const names = lease.fetched;
  if (!names.length) return;
  const people = await ctx.db
    .select()
    .from(actor)
    .where(inArray(actor.id, [lease.requesterId, lease.personId]));
  const requester = people.find((p) => p.id === lease.requesterId);
  const person = people.find((p) => p.id === lease.personId);
  const who =
    requester?.kind === "agent"
      ? `@${requester.handle} (Agent von ${person?.name ?? "jemandem"})`
      : (requester?.name ?? "jemandem");
  const reminder = await ctx.audit.insert("request", {
    ownerId: bundle.ownerId,
    requesterId: bundle.ownerId,
    action: { where: bundle.rotationUrl ?? bundle.name },
    question: {
      question: `Zugriff von ${who} auf ${names.join(", ")} beendet`,
      activity: `Beim Anbieter wechseln: ${names.join(", ")}.`,
      blocker: "",
      options: [],
      recommended: "",
      reason:
        "Diese Werte wurden abgerufen und funktionieren weiter, bis du sie beim Anbieter änderst.",
      fallback: "Die Namen stehen im Verlauf.",
    },
    deadline: new Date(+ctx.now + 7 * 86400000).toISOString(),
  });
  await notifyOwner(ctx, reminder);
}

const leases = defineOp({
  name: "key.leases",
  mcp: "code-only",
  kind: "read",
  summary: "List visible requests, decisions, time limits and fetched names.",
  input: z.strictObject({ bundle: slug.optional() }),
  async handler(ctx, i) {
    return ctx.db
      .select({
        lease: keyLease,
        bundle: keyBundle.name,
        rotationUrl: keyBundle.rotationUrl,
      })
      .from(keyLease)
      .innerJoin(keyBundle, eq(keyBundle.id, keyLease.bundleId))
      .where(
        and(
          or(
            eq(keyLease.requesterId, ctx.actor.id),
            eq(keyLease.personId, ctx.actor.id),
            and(
              eq(keyLease.vouched, true),
              eq(keyBundle.ownerId, ctx.actor.id),
            ),
          ),
          i.bundle ? eq(keyBundle.name, i.bundle) : undefined,
        ),
      )
      .orderBy(desc(keyLease.createdAt));
  },
});
const end = defineOp({
  name: "key.end",
  mcp: "code-only",
  kind: "write",
  summary:
    "End a single grant now and identify fetched names to rotate at their provider.",
  positional: ["id"],
  input: z.strictObject({ id: recordId }),
  async handler(ctx, { id }) {
    const row = found(
      await ctx.db.query.keyLease.findFirst({ where: eq(keyLease.id, id) }),
      "Grant",
    );
    const b = found(
      await ctx.db.query.keyBundle.findFirst({
        where: eq(keyBundle.id, row.bundleId),
      }),
      "Bundle",
    );
    if (
      ctx.actor.kind !== "human" ||
      (b.ownerId !== ctx.actor.id && row.personId !== ctx.actor.id)
    )
      forbidden("Only the person or bundle owner may end this grant.");
    if (!row.revokedAt) {
      await ctx.audit.update("key_lease", row, {
        revokedAt: ctx.now.toISOString(),
        remindedAt: ctx.now.toISOString(),
      });
      if (ctx.actor.id !== b.ownerId) await rotationReminder(ctx, b, row);
    }
    return { rotate: row.fetched, rotationUrl: b.rotationUrl };
  },
});
export async function expireKeyLeases(ctx: RunContext) {
  const expired = await ctx.db
    .select()
    .from(keyLease)
    .where(
      and(
        lte(keyLease.expiresAt, ctx.now.toISOString()),
        isNull(keyLease.remindedAt),
      ),
    )
    .limit(100);
  for (const row of expired) {
    await ctx.audit.update("key_lease", row, {
      remindedAt: ctx.now.toISOString(),
    });
    if (!row.revokedAt && row.fetched.length) {
      const b = await ctx.db.query.keyBundle.findFirst({
        where: eq(keyBundle.id, row.bundleId),
      });
      if (b) await rotationReminder(ctx, b, row);
    }
    await ctx.audit.flush(
      "Key grant expired. Fetched names are recorded for rotation.",
    );
  }
}
const overview = defineOp({
  name: "key.overview",
  mcp: "code-only",
  kind: "read",
  summary:
    "One read for a key screen: visible bundles with standing access by name, each key's last change, and the live grants you may see. Names only, never values.",
  input: z.strictObject({}),
  async handler(ctx) {
    const me = personOf(ctx.actor);
    const bundles = (
      await ctx.db
        .select()
        .from(keyBundle)
        .where(isNull(keyBundle.archivedAt))
        .orderBy(keyBundle.name)
    ).filter((b) => visibleBundle(ctx, b));
    const ids = bundles.map((b) => b.id);
    const [people, groups, versions, grants] = await Promise.all([
      ctx.db
        .select({
          id: actor.id,
          handle: actor.handle,
          name: actor.name,
          kind: actor.kind,
          role: actor.role,
          ownerId: actor.ownerId,
          disabledAt: actor.disabledAt,
        })
        .from(actor),
      ctx.db.select().from(keyGroup).orderBy(keyGroup.name),
      ids.length
        ? ctx.db
            .select({
              bundleId: keyVersion.bundleId,
              name: keyVersion.name,
              version: keyVersion.version,
              createdAt: keyVersion.createdAt,
            })
            .from(keyVersion)
            .where(inArray(keyVersion.bundleId, ids))
            .orderBy(desc(keyVersion.version))
        : [],
      ids.length
        ? ctx.db
            .select()
            .from(keyLease)
            .where(
              and(
                inArray(keyLease.bundleId, ids),
                eq(keyLease.stage, "ready"),
                isNull(keyLease.revokedAt),
                gt(keyLease.expiresAt, ctx.now.toISOString()),
              ),
            )
            .orderBy(keyLease.expiresAt)
        : [],
    ]);
    const who = (id: string) => {
      const p = people.find((x) => x.id === id);
      return p
        ? { id: p.id, handle: p.handle, name: p.name, kind: p.kind }
        : { id, handle: "", name: "", kind: "human" as const };
    };
    const self = people.find((p) => p.id === me);
    const humans = people.filter((p) => p.kind === "human" && !p.disabledAt);
    return {
      people: humans.map((p) => ({ ...who(p.id), role: p.role })),
      groups: groups.map((g) => ({
        name: g.name,
        members: g.members.map((id) => who(id).handle).filter(Boolean),
      })),
      bundles: await Promise.all(
        bundles.map(async (b) => {
          const mine = b.ownerId === me;
          const usable =
            !!self &&
            (await standing(ctx, b, { ...self } as typeof actor.$inferSelect));
          return {
            name: b.name,
            personal: isPersonal(b),
            purpose: b.purpose,
            owner: who(b.ownerId),
            mine,
            // You can reveal and copy here without a request.
            usable: usable && (!b.alwaysAsk || mine),
            alwaysAsk: b.alwaysAsk,
            lowRisk: b.lowRisk,
            rotationUrl: b.rotationUrl,
            access: {
              people: b.standing.map(who),
              roles: b.roles,
              groups: b.groups.map(
                (id) => groups.find((g) => g.id === id)?.name ?? "",
              ),
            },
            keys: b.variables.map((name) => {
              const latest = versions.find(
                (v) => v.bundleId === b.id && v.name === name,
              );
              return {
                name,
                services: Object.keys(b.aliases).filter(
                  (alias) => b.aliases[alias] === name,
                ),
                version: latest?.version ?? 0,
                changedAt: latest?.createdAt ?? null,
              };
            }),
            grants: grants
              .filter(
                (g) =>
                  g.bundleId === b.id &&
                  g.revision === b.revision &&
                  (mine || g.personId === me || g.requesterId === ctx.actor.id),
              )
              .map((g) => ({
                id: g.id,
                batch: g.batchId,
                to: who(g.requesterId),
                person: who(g.personId),
                names: g.selected,
                fetched: g.fetched,
                until: g.expiresAt,
                automatic: g.automatic,
              })),
          };
        }),
      ),
    };
  },
});
export const keyOps = [
  ...bundleOps,
  ...valueOps,
  ask,
  orderStatus,
  fetchKeys,
  end,
  leases,
  overview,
  ...sshOps,
] as const;
