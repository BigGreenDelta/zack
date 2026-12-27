import { t } from "@zack/i18n";
import { eq } from "drizzle-orm";
import { agentCandidate, agentFront } from "./agent-name.ts";
import { actor } from "./db/schema.ts";
import { agentAlias } from "./db/schema-ours.ts";
import { validation } from "./errors.ts";
import { languageOfActor } from "./language.ts";
import type { Actor, OpContext, RunContext } from "./ops/define.ts";

export async function ownedHandle(
  ctx: OpContext,
  front: string,
  person: Actor,
  current?: Actor,
  generated = false,
) {
  for (let number = 1; ; number++) {
    const handle = agentCandidate(front, person.handle, number);
    if (!handle)
      validation(
        t(await languageOfActor(ctx.db, ctx.actor), "serverErrors.longOwner"),
      );
    if (handle === current?.handle) return handle;
    if (await ctx.db.query.actor.findFirst({ where: eq(actor.handle, handle) }))
      continue;
    const [alias] = await ctx.db
      .select()
      .from(agentAlias)
      .where(eq(agentAlias.handle, handle));
    if (
      !alias ||
      alias.agentId === current?.id ||
      (!generated && number === 1 && alias.ownerId === person.id)
    )
      return handle;
  }
}

export async function moveAgents(
  ctx: RunContext,
  before: Actor,
  person: Actor,
) {
  const agents = await ctx.db
    .select()
    .from(actor)
    .where(eq(actor.ownerId, person.id))
    .orderBy(actor.handle);
  for (const agent of agents) {
    if (agent.kind !== "agent" || !agent.handle.endsWith(`-${before.handle}`))
      continue;
    const front = agentFront(agent.handle, before.handle);
    const handle = await ownedHandle(ctx, front, person, agent, true);
    await ctx.audit.update("actor", agent, { handle });
  }
}
