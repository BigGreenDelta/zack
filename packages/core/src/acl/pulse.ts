import type { OpContext } from "../ops/define.ts";
import { readPulse as read } from "../ops/system.ts";
import { readAs } from "./identity.ts";

/** The counts on the app's icon, with the caller's own rights. */
export function readPulse(
  ctx: Pick<OpContext, "db" | "actor" | "now" | "connectionId">,
) {
  return readAs({ ...ctx, via: "api" }, (db) => read({ ...ctx, db }));
}
