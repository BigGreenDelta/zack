import { isNull } from "drizzle-orm";
import { z } from "zod";
import { keyBundle } from "../db/schema.ts";
import { forbidden, found, validation } from "../errors.ts";
import { defineOp, type RunContext } from "./define.ts";
import {
  collectionOf,
  isCollection,
  splitRef,
  variable,
  visibleBundle,
} from "./key-bundles.ts";
import { activeGrants, approvedKey, granted } from "./key-grants.ts";
import { countAttempt, readValue, versionsOf } from "./key-values.ts";
import { requestLine } from "./request-text.ts";

export const fetchKeys = defineOp({
  name: "key.fetch",
  kind: "write",
  summary:
    "Use zack keys run <collection | collection/NAME | NAME…> -- <program> to inject approved values locally under their real names. MCP returns instructions.",
  input: z.strictObject({
    names: z.array(requestLine(161)).min(1).max(64),
    machine: requestLine(120).optional(),
  }),
  prepare: countAttempt,
  async handler(ctx, input) {
    if (ctx.via === "mcp")
      return {
        delivery:
          "Use zack keys run <approved names> -- <program> on the destination machine.",
      };
    if (ctx.via !== "cli" && ctx.via !== "api")
      forbidden("Use the private CLI or REST for process injection.");
    const active = await activeGrants(ctx);
    const values: Record<string, string> = {};
    const source: Record<string, string> = {};
    const fetched = new Map<string, Set<string>>();
    // Per collection: its id and the names taken from it.
    const taken = new Map<string, string[]>();
    for (const ref of new Set(input.names))
      for (const want of expand(active.grants, ref, input.machine)) {
        const { bundle, lease, name } = await approvedKey(
          ctx,
          active,
          want.name,
          input.machine,
          want.bundleId ?? (await collectionId(ctx, want.collection)),
        );
        variable.parse(name); // Also protect grants created before a name was reserved.
        // One process gets one DATABASE_URL: two collections cannot both set it.
        if (source[name] && source[name] !== collectionOf(bundle))
          validation(
            `${name} would come from ${source[name]} and ${collectionOf(bundle)}. Run one collection at a time.`,
          );
        source[name] = collectionOf(bundle);
        const row = found(
          (await versionsOf(ctx, bundle, name))[0],
          "Key value",
        );
        values[name] = await readValue(ctx, row);
        taken.set(bundle.id, [...(taken.get(bundle.id) ?? []), name]);
        const names = fetched.get(lease.id) ?? new Set(lease.fetched);
        names.add(name);
        fetched.set(lease.id, names);
      }
    for (const { lease } of active.grants) {
      const names = fetched.get(lease.id);
      if (names)
        await ctx.audit.update("key_lease", lease, { fetched: [...names] });
    }
    // One record per collection, so history names where each value came from.
    for (const [bundleId, names] of taken)
      await ctx.audit.insert("key_access", {
        actorId: ctx.actor.id,
        action: "process",
        bundleId,
        names: [...new Set(names)],
      });
    return { values };
  },
});

type Grant = Awaited<ReturnType<typeof activeGrants>>["grants"][number];
/**
 * The keys one reference fetches among the caller's grants: `praxis` is
 * every name the grants on that collection cover, `praxis/NAME` one key,
 * a bare NAME or alias the one granted collection that has it. A bundle id
 * of undefined lets approvedKey explain what is missing.
 */
/** The id of a collection the caller can see, for explaining a missing grant. */
async function collectionId(ctx: RunContext, collection?: string) {
  if (collection === undefined) return undefined;
  const rows = await ctx.db
    .select()
    .from(keyBundle)
    .where(isNull(keyBundle.archivedAt));
  const hit = rows.find(
    (b) => isCollection(b, collection) && visibleBundle(ctx, b),
  );
  return found(hit, `Collection ${collection}`).id;
}
function expand(
  grants: Grant[],
  ref: string,
  machine?: string,
): { bundleId?: string; name: string; collection?: string }[] {
  const usable = grants.filter(
    ({ lease }) => !lease.machine || lease.machine === machine,
  );
  const { collection, name } = splitRef(ref);
  if (collection !== undefined) {
    const hit = usable.find(({ bundle }) => isCollection(bundle, collection));
    // Without a grant the handler finds the collection, so the refusal can
    // say whether the key still waits, was refused or ended.
    return [{ bundleId: hit?.bundle.id, name, collection }];
  }
  const whole = usable.filter(({ bundle }) => isCollection(bundle, ref));
  const single = usable.filter(({ bundle, lease }) =>
    lease.selected.includes(bundle.aliases[ref] ?? ref),
  );
  const ids = new Set([...whole, ...single].map((g) => g.bundle.id));
  if (ids.size > 1)
    validation(
      granted(
        ref,
        [...whole, ...single].map((g) => collectionOf(g.bundle)),
      ),
    );
  if (whole.length)
    return [...new Set(whole.flatMap(({ lease }) => lease.selected))].map(
      (n) => ({ bundleId: whole[0].bundle.id, name: n }),
    );
  return [{ bundleId: single[0]?.bundle.id, name: ref }];
}
