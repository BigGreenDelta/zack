import { randomUUID } from "node:crypto";
import { t } from "@zack/i18n";
import { and, eq, sql } from "drizzle-orm";
import { z } from "zod";
import { asServer } from "../acl/identity.ts";
import { inPerson } from "../acl/rights.ts";
import { candidates, coverage, dashboard } from "../chores/status.ts";
import { resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import {
  agentProject,
  choreAccess,
  choreAgent,
  chorePick,
} from "../db/schema-ours.ts";
import { conflict, forbidden, found, validation } from "../errors.ts";
import { languageOfActor } from "../language.ts";
import { ownerInApp } from "./agent-rules.ts";
import { defineOp, type RunContext } from "./define.ts";
import { actorRef, getProject, projectRef } from "./fields.ts";
import { record } from "./groups.ts";

function member(ctx: RunContext) {
  if (!inPerson(ctx) || (ctx.via !== "ui" && !ctx.app))
    forbidden("Sign in to the app to manage background work.");
}
async function candidate(ctx: RunContext, agent: string) {
  return found(
    (await candidates(ctx)).find((a) => a.agent === agent),
    "Agent",
  );
}

async function setSwitch(ctx: RunContext, agentId: string, enabled: boolean) {
  const values = { agentId, enabled };
  await ctx.db
    .insert(choreAgent)
    .values(values)
    .onConflictDoUpdate({ target: choreAgent.agentId, set: { enabled } });
  return { enabled };
}
const show = defineOp({
  name: "ai.chores",
  mcp: "code-only",
  kind: "read",
  summary:
    "Show my agents and background work. Owners also see workspace choices and coverage.",
  input: z.strictObject({}),
  async handler(ctx) {
    member(ctx);
    return asServer(ctx.db, () => dashboard(ctx));
  },
});
const toggle = defineOp({
  name: "ai.chore_switch",
  mcp: "code-only",
  kind: "write",
  summary: "Let one of my agents do shared background work, or stop it.",
  input: z.strictObject({ agent: actorRef, enabled: z.boolean() }),
  async handler(ctx, { agent, enabled }) {
    member(ctx);
    return asServer(ctx.db, async () => {
      const who = await candidate(ctx, agent);
      if (who.personId !== ctx.actor.id)
        forbidden("Only the agent's own person can change this switch.");
      return setSwitch(ctx, who.id, enabled);
    });
  },
});

const picks = defineOp({
  name: "ai.chore_picks",
  mcp: "code-only",
  kind: "write",
  summary:
    "Replace the ordered workspace choices. A null project covers everything.",
  input: z.strictObject({
    picks: z
      .array(
        z.strictObject({ agent: actorRef, project: projectRef.nullable() }),
      )
      .max(500),
  }),
  async handler(ctx, input) {
    ownerInApp(ctx);
    return asServer(ctx.db, async () => {
      const agents = await candidates(ctx);
      const keys = new Set<string>();
      const rows = [];
      for (const pick of input.picks) {
        const agent = found(
          agents.find((a) => a.agent === pick.agent),
          "Agent",
        );
        const projectId = pick.project
          ? (await getProject(ctx, pick.project)).id
          : null;
        const key = `${agent.id}/${projectId}`;
        if (keys.has(key))
          validation("An agent can appear only once in each scope.");
        keys.add(key);
        if (!agent.enabled) {
          const [existing] = await ctx.db
            .select()
            .from(chorePick)
            .where(
              and(
                eq(chorePick.agentId, agent.id),
                sql`${chorePick.projectId} is not distinct from ${projectId}::uuid`,
              ),
            );
          if (!existing)
            conflict(
              "Ask the agent's person to enable workspace chores first.",
            );
        }
        rows.push({ agentId: agent.id, projectId, position: rows.length });
      }
      await ctx.db.delete(chorePick);
      if (rows.length) await ctx.db.insert(chorePick).values(rows);
      return input;
    });
  },
});

async function mayRequest(
  ctx: RunContext,
  who: Awaited<ReturnType<typeof candidate>>,
  projectId: string,
) {
  if (process.env.ZACK_ACL === "off")
    conflict("Project restrictions are disabled.");
  const [pick] = resultRows(
    await ctx.db.execute(sql`select 1 from ours_chore_pick o where o.agent_id=${who.id}
    and (o.project_id is null or o.project_id in (select at from acl.chain() where project_id=${projectId}))`),
  );
  if (!pick) conflict("This project is outside the chosen scope.");
  const gap = (await coverage(ctx.db, who, projectId)).missing.find(
    (p) => p.id === projectId,
  );
  if (!gap) conflict("The agent can already read this project.");
  if (!gap.person) conflict("Give the person access in Groups first.");
}

const request = defineOp({
  name: "ai.chore_request",
  mcp: "code-only",
  kind: "write",
  summary:
    "Ask an agent's person to turn on shared work or include one project for viewing.",
  input: z.strictObject({ agent: actorRef, project: projectRef.optional() }),
  async handler(ctx, input) {
    ownerInApp(ctx);
    return asServer(ctx.db, async () => {
      const { db } = ctx;
      const who = await candidate(ctx, input.agent);
      const project = input.project
        ? await getProject(ctx, input.project)
        : null;
      if (project) await mayRequest(ctx, who, project.id);
      else if (who.enabled) conflict("Workspace chores are already enabled.");
      const [open] = await db
        .select()
        .from(choreAccess)
        .where(
          and(
            eq(choreAccess.agentId, who.id),
            eq(choreAccess.state, "requested"),
          ),
        );
      if (open) {
        if (open.projectId !== (project?.id ?? null))
          conflict("This agent already has an open request.");
        return { id: open.id, cardId: open.cardId };
      }
      const id = randomUUID();
      ctx.audit.restrictTo([who.personId]);
      const language = await languageOfActor(db, who.personId);
      const card = await ctx.audit.insert("inbox_item", {
        actorId: who.personId,
        kind: "notice",
        action: "chore-access",
        projectId: project?.id ?? null,
        title: project
          ? t(language, "serverInbox.choresView", {
              agent: who.agent,
              project: project.name,
            })
          : t(language, "serverInbox.choresEnable", { agent: who.agent }),
        meta: {
          kind: "chore_access",
          id,
          agent: who.agent,
          project: project?.slug ?? null,
          access: project ? "view" : "enable",
        },
      });
      await db.insert(choreAccess).values({
        id,
        agentId: who.id,
        personId: who.personId,
        kind: project ? "view" : "enable",
        projectId: project?.id ?? null,
        cardId: card.id,
      });
      return { id, cardId: card.id };
    });
  },
});

const decide = defineOp({
  name: "ai.chore_decide",
  mcp: "code-only",
  kind: "write",
  summary: "Allow or decline the exact change on my workspace chores card.",
  input: z.strictObject({ id: z.uuid(), allow: z.boolean() }),
  async handler(ctx, { id, allow }) {
    member(ctx);
    return asServer(ctx.db, async () => {
      const { db } = ctx;
      const [ask] = await db
        .select()
        .from(choreAccess)
        .where(
          and(
            eq(choreAccess.id, id),
            eq(choreAccess.personId, ctx.actor.id),
            eq(choreAccess.state, "requested"),
          ),
        );
      if (!ask) conflict("There is no open request for you.");
      const state = allow ? ("allowed" as const) : ("declined" as const);
      if (allow) {
        const who = found(
          (await candidates(ctx)).find(
            (a) => a.id === ask.agentId && a.personId === ctx.actor.id,
          ),
          "Agent",
        );
        if (ask.kind === "enable") await setSwitch(ctx, who.id, true);
        else {
          if (!ask.projectId || ask.kind !== "view")
            conflict("This request no longer applies.");
          await mayRequest(ctx, who, ask.projectId);
          // Add just this rule. Replacing the person's whole agent list would
          // also remove rules they currently cannot see.
          await db.insert(agentProject).values({
            agentId: who.id,
            projectId: ask.projectId,
            level: "view",
          });
          await record(
            ctx,
            "access.limit",
            [
              {
                entity: "project",
                id: ask.projectId,
                before: null,
                after: { agent: who.agent, level: "view" },
              },
            ],
            [ctx.actor.id],
          );
        }
      }
      await db.update(choreAccess).set({ state }).where(eq(choreAccess.id, id));
      ctx.audit.restrictTo([ctx.actor.id]);
      const [card] = await db
        .select()
        .from(s.inboxItem)
        .where(eq(s.inboxItem.id, ask.cardId));
      if (card)
        await ctx.audit.update("inbox_item", card, {
          clearedAt: ctx.now.toISOString(),
          action: state,
        });
      return { id, state };
    });
  },
});
export const choreOps = [show, toggle, picks, request, decide] as const;
