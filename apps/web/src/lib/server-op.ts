import { createServerFn } from "@tanstack/react-start";
import { getRequestHeaders } from "@tanstack/react-start/server";
import {
  type Envelope,
  invokeOp,
  normalizeOpError,
  operations,
} from "@zack/core";
import { sessionActor } from "../server/auth.server";
import { getRuntime } from "../server/runtime.server";

const readOps = new Set<string>(
  operations.filter((op) => op.kind === "read").map((op) => op.name),
);

/**
 * Runs a read op for server-side rendering with the session of the incoming
 * request. Writes always go through REST from the browser. Returns the
 * envelope as JSON text, so SSR sees exactly what REST would send.
 */
export const serverOp = createServerFn({ method: "GET" })
  .validator((data: { name: string; input: unknown }) => data)
  .handler(async ({ data }) =>
    JSON.stringify(await run(data.name, data.input)),
  );

async function run(name: string, input: unknown): Promise<Envelope<unknown>> {
  try {
    if (!readOps.has(name))
      return {
        ok: false,
        error: { code: "forbidden", message: "Only read operations." },
      };
    const actor = await sessionActor(getRequestHeaders());
    if (!actor || actor.disabledAt)
      return {
        ok: false,
        error: { code: "unauthorized", message: "Bitte anmelden." },
      };
    const { db, bus } = await getRuntime();
    return {
      ok: true,
      data: await invokeOp(
        { db, bus, actor, via: "ui", now: new Date() },
        name,
        input,
      ),
    };
  } catch (error) {
    const { code, message, hint } = normalizeOpError(error);
    return { ok: false, error: { code, message, hint } };
  }
}
