import { remainingTime } from "../deadline.ts";
import { OpError } from "../errors.ts";
import type { OpContext } from "../ops/define.ts";
import {
  invokeOpWithEvents,
  manifest,
  normalizeOpError,
} from "../ops/index.ts";
import type { CodeProvider } from "./contract.ts";

/** What a read-only program says when it reaches a write: the apply call to send. */
export function readOnlyWrite(name: string, input: unknown) {
  const write = JSON.stringify({ op: name, input: input ?? {} });
  return `zack.${name} writes, and execute only reads. Send it with apply: {"writes":[${write.length > 320 ? `{"op":"${name}","input":{…}}` : write}]}`;
}

export function zackProvider(
  actorId: string,
  currentContext: () => Promise<OpContext>,
  dryRun: boolean,
  entries = manifest,
  /** Reject writes before dispatch, naming the apply call instead. */
  readOnly = false,
): CodeProvider {
  return {
    namespace: "zack",
    methods: entries.map(({ name, kind }) => ({
      name,
      kind,
      async invoke(input, deadline) {
        if (readOnly && kind !== "read")
          throw new OpError("forbidden", readOnlyWrite(name, input));
        try {
          remainingTime(deadline);
          const ctx = await currentContext();
          if (ctx.actor.id !== actorId)
            throw new OpError("forbidden", "Caller identity changed.");
          remainingTime(deadline);
          return await invokeOpWithEvents(
            {
              ...ctx,
              externalAgentCreation: true,
              via: name.startsWith("key.") ? "mcp" : ctx.via,
              deadline,
              readonly: ctx.readonly || dryRun,
            },
            name,
            input,
          );
        } catch (error) {
          throw normalizeOpError(error, name);
        }
      },
    })),
  };
}
