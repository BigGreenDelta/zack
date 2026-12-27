import { createServerFn } from "@tanstack/react-start";
import { getRequestHeaders } from "@tanstack/react-start/server";
import { agentAlias } from "../../../../packages/core/src/db/schema-ours";
import { sessionIdentity } from "../server/auth.server";
import { getRuntime } from "../server/runtime.server";

/** The browser can label old links without offering aliases as new mentions. */
const readAliases = createServerFn({ method: "GET" }).handler(async () => {
  const who = await sessionIdentity(getRequestHeaders());
  if (!who || who.actor.disabledAt || who.actor.kind !== "human") return [];
  const { db } = await getRuntime();
  return db.select().from(agentAlias);
});

export const aliasesQuery = {
  queryKey: ["op", "actor.list", "aliases"] as const,
  queryFn: () => readAliases(),
};
