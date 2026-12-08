import { and, eq, isNull } from "drizzle-orm";
import { z } from "zod";
import { keyBundle, keyLease, requestSecret } from "../db/schema.ts";
import { conflict, forbidden, found, validation } from "../errors.ts";
import { defineOp, type RunContext } from "./define.ts";
import { actorRef, getActor, slug } from "./fields.ts";
import { requestLine, requestText } from "./request-text.ts";

export function configuredStore() {
  const store = process.env.ZACK_KEY_STORE;
  if (store !== "1password" && store !== "fake")
    conflict("Key access is disabled. Configure ZACK_KEY_STORE first.");
  return store;
}
export async function bundleByName(
  ctx: RunContext,
  name: string,
  owned = false,
) {
  const row = found(
    await ctx.db.query.keyBundle.findFirst({ where: eq(keyBundle.name, name) }),
    "Bundle",
  );
  if (owned && (ctx.actor.kind !== "human" || row.ownerId !== ctx.actor.id))
    forbidden("Only the human bundle owner can manage access.");
  return row;
}
export const minutes = z.number().int().min(1).max(10080);
const variable = z
  .string()
  .regex(/^[A-Z][A-Z0-9_]{0,79}$/)
  .refine(
    (v) =>
      !/^(?:OP_|ZACK_|LD_|DYLD_|NODE_|BUN_|PYTHON|BASH|GIT_|SSH_|PATH$|HOME$|ENV$|SHELL$)/.test(
        v,
      ),
    "Choose an application variable name.",
  );
const metadata = {
  purpose: requestLine(160),
  vault: slug,
  variables: z.array(variable).min(1).max(100),
  machines: z.array(slug).max(100),
  rotationUrl: z
    .url({ protocol: /^https$/ })
    .max(500)
    .refine((v) => {
      const u = URL.parse(v);
      if (!u) return false;
      return !u.username && !u.password && !u.search && !u.hash;
    }, "Use a public HTTPS rotation page."),
  lowRisk: z.boolean(),
};
const create = defineOp({
  name: "key.create",
  kind: "write",
  summary: "Create a bundle with names and public references only.",
  positional: ["bundle"],
  input: z.strictObject({
    bundle: slug,
    ...metadata,
    lowRisk: z.boolean().default(false),
    machines: metadata.machines.default([]),
  }),
  async handler(ctx, { bundle, ...data }) {
    if (ctx.actor.kind !== "human") forbidden("Only people can own bundles.");
    requestText(JSON.stringify(data));
    return ctx.audit.insert("key_bundle", {
      ...data,
      name: bundle,
      ownerId: ctx.actor.id,
    });
  },
});
const update = defineOp({
  name: "key.update",
  kind: "write",
  summary: "Update bundle metadata and invalidate pending approvals.",
  positional: ["bundle"],
  input: z.strictObject(metadata).partial().extend({ bundle: slug }),
  async handler(ctx, { bundle, ...data }) {
    const row = await bundleByName(ctx, bundle, true);
    if (row.archivedAt) conflict("Bundle is archived.");
    requestText(JSON.stringify(data));
    return ctx.audit.update("key_bundle", row, {
      ...data,
      revision: row.revision + 1,
      rules:
        data.lowRisk === false ||
        data.variables ||
        (data.vault && data.vault !== row.vault)
          ? {}
          : row.rules,
      standing: data.vault && data.vault !== row.vault ? [] : row.standing,
    });
  },
});
const archive = defineOp({
  name: "key.archive",
  kind: "write",
  summary: "Close a bundle to new grants.",
  positional: ["bundle"],
  input: z.strictObject({ bundle: slug }),
  async handler(ctx, { bundle }) {
    const row = await bundleByName(ctx, bundle, true);
    return ctx.audit.update("key_bundle", row, {
      archivedAt: ctx.now.toISOString(),
      revision: row.revision + 1,
      rules: {},
      standing: [],
    });
  },
});
const list = defineOp({
  name: "key.list",
  kind: "read",
  summary: "List bundle metadata, owners and standing access.",
  input: z.strictObject({ archived: z.boolean().default(false) }),
  async handler(ctx, { archived }) {
    return ctx.db
      .select()
      .from(keyBundle)
      .where(archived ? undefined : isNull(keyBundle.archivedAt));
  },
});
const who = z.strictObject({ bundle: slug, person: actorRef });
async function member(ctx: RunContext, input: z.output<typeof who>) {
  const bundle = await bundleByName(ctx, input.bundle, true);
  if (bundle.archivedAt) conflict("Bundle is archived.");
  const person = await getActor(ctx, input.person, false);
  if (person.kind !== "human") validation("Choose a person.");
  return { bundle, person };
}
const grant = defineOp({
  name: "key.grant",
  kind: "write",
  summary: "Record standing access for a person.",
  positional: ["bundle", "person"],
  input: who,
  async handler(ctx, input) {
    const { bundle, person } = await member(ctx, input);
    if (person.disabledAt) forbidden("Person is disabled.");
    return ctx.audit.update("key_bundle", bundle, {
      standing: [...new Set([...bundle.standing, person.id])],
    });
  },
});
const rule = defineOp({
  name: "key.rule",
  kind: "write",
  summary:
    "Set a low-risk auto-release limit in minutes. Zero removes the rule.",
  positional: ["bundle", "person"],
  input: who.extend({ maxMinutes: z.number().int().min(0).max(10080) }),
  async handler(ctx, input) {
    const { bundle, person } = await member(ctx, input);
    const rules = { ...bundle.rules };
    if (input.maxMinutes) {
      if (!bundle.lowRisk || person.disabledAt)
        forbidden("Choose an active person and a low-risk bundle.");
      rules[person.id] = input.maxMinutes;
    } else delete rules[person.id];
    return ctx.audit.update("key_bundle", bundle, {
      rules,
      revision: bundle.revision + 1,
    });
  },
});
const revoke = defineOp({
  name: "key.revoke",
  kind: "write",
  summary:
    "Withdraw standing access and outstanding grants. Rotate upstream values.",
  positional: ["bundle", "person"],
  input: who,
  async handler(ctx, input) {
    const bundle = await bundleByName(ctx, input.bundle, true);
    const person = await getActor(ctx, input.person, false);
    const rules = { ...bundle.rules };
    delete rules[person.id];
    await ctx.audit.update("key_bundle", bundle, {
      rules,
      standing: bundle.standing.filter((id) => id !== person.id),
    });
    const leases = await ctx.db
      .select()
      .from(keyLease)
      .where(
        and(eq(keyLease.bundleId, bundle.id), eq(keyLease.personId, person.id)),
      );
    for (const lease of leases) {
      if (lease.revokedAt) continue;
      await ctx.audit.update("key_lease", lease, {
        revokedAt: ctx.now.toISOString(),
      });
      const secret = await ctx.db.query.requestSecret.findFirst({
        where: eq(requestSecret.requestId, lease.id),
      });
      if (secret?.sealed)
        await ctx.audit.update("request_secret", secret, {
          sealed: null,
          expiredAt: ctx.now.toISOString(),
        });
    }
    return {
      rotate: bundle.variables,
      rotationUrl: bundle.rotationUrl,
      priorScopes: leases
        .filter((l) => l.expiresAt)
        .map((l) => ({ account: `zack-${l.id}`, ...l.scope })),
      accounts: leases.filter((l) => l.expiresAt).map((l) => `zack-${l.id}`),
    };
  },
});
export const bundleOps = [
  create,
  list,
  update,
  archive,
  grant,
  revoke,
  rule,
] as const;
