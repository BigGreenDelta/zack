import { z } from "zod";
import { forbidden, found } from "../errors.ts";
import { defineOp } from "./define.ts";
import { variable } from "./key-bundles.ts";
import { activeGrants, approvedKey } from "./key-grants.ts";
import { countAttempt, readValue, versionsOf } from "./key-values.ts";
import { requestLine } from "./request-text.ts";

export const fetchKeys = defineOp({
  name: "key.fetch",
  kind: "write",
  summary:
    "Use zack keys run <names…> -- <program> to inject approved values locally. MCP returns instructions.",
  input: z.strictObject({
    names: z.array(requestLine(80)).min(1).max(64),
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
    const fetched = new Map<string, Set<string>>();
    for (const inputName of new Set(input.names)) {
      const { bundle, lease, name } = await approvedKey(
        ctx,
        active,
        inputName,
        input.machine,
      );
      variable.parse(name); // Also protect grants created before a name was reserved.
      const row = found((await versionsOf(ctx, bundle, name))[0], "Key value");
      values[name] = await readValue(ctx, row);
      const names = fetched.get(lease.id) ?? new Set(lease.fetched);
      names.add(name);
      fetched.set(lease.id, names);
    }
    for (const { lease } of active.grants) {
      const names = fetched.get(lease.id);
      if (names)
        await ctx.audit.update("key_lease", lease, { fetched: [...names] });
    }
    await ctx.audit.insert("key_access", {
      actorId: ctx.actor.id,
      action: "process",
      names: Object.keys(values),
    });
    return { values };
  },
});
