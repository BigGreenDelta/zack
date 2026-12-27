import { randomUUID } from "node:crypto";
import { t } from "@zack/i18n";
import { and, eq, isNull, sql } from "drizzle-orm";
import { z } from "zod";
import { scopesFor } from "../access.ts";
import { asServer } from "../acl/identity.ts";
import { inPerson } from "../acl/rights.ts";
import { retryFiling } from "../chores/filing.ts";
import { returnUnpicked } from "../chores/queue.ts";
import { retryWiki } from "../chores/retry.ts";
import { appendScope, requestedScope } from "../chores/scope.ts";
import { candidates, coverage, dashboard } from "../chores/status.ts";
import { resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import {
  agentProject,
  choreAccess,
  choreAgent,
  chorePick,
  signInName,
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

async function setSwitch(
  ctx: RunContext,
  agentId: string,
  enabled: boolean,
  atOnce?: number,
) {
  const values = { enabled, ...(atOnce && { atOnce }) };
  const [row] = await ctx.db
    .insert(choreAgent)
    .values({ agentId, ...values })
    .onConflictDoUpdate({ target: choreAgent.agentId, set: values })
    .returning({ enabled: choreAgent.enabled, atOnce: choreAgent.atOnce });
  if (!enabled) await returnUnpicked(ctx.db, ctx.now, agentId);
  return row;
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
const retry = defineOp({
  name: "ai.chore_retry",
  mcp: "code-only",
  kind: "write",
  summary:
    "Queue a failed wiki check again using the current pages, or go on filing my source.",
  input: z.strictObject({ id: z.uuid() }),
  async handler(ctx, { id }) {
    member(ctx);
    if (await asServer(ctx.db, () => retryFiling(ctx, id)))
      return { queued: true };
    ownerInApp(ctx);
    return { queued: await asServer(ctx.db, () => retryWiki(ctx, id)) };
  },
});

const toggle = defineOp({
  name: "ai.chore_switch",
  mcp: "code-only",
  kind: "write",
  summary:
    "Let one of my agents do shared background work, or stop it. Sets how many chores it runs at once.",
  input: z.strictObject({
    agent: actorRef,
    enabled: z.boolean(),
    atOnce: z
      .number()
      .int()
      .min(1)
      .max(8)
      .optional()
      .describe("Chores at the same time. Starts at 1."),
  }),
  async handler(ctx, { agent, enabled, atOnce }) {
    member(ctx);
    return asServer(ctx.db, async () => {
      const who = await candidate(ctx, agent);
      if (who.personId !== ctx.actor.id)
        forbidden("Only the agent's own person can change this switch.");
      return setSwitch(ctx, who.id, enabled, atOnce);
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
      // Retaining an existing choice must never turn the switch back on.
      const existing = await ctx.db
        .select({
          id: chorePick.agentId,
          agent: s.actor.handle,
          projectId: chorePick.projectId,
        })
        .from(chorePick)
        .innerJoin(s.actor, eq(s.actor.id, chorePick.agentId));
      const keys = new Set<string>();
      const rows = [];
      for (const pick of input.picks) {
        const projectId = pick.project
          ? (await getProject(ctx, pick.project)).id
          : null;
        const active = agents.find((a) => a.agent === pick.agent);
        const retained = existing.find(
          (p) => p.agent === pick.agent && p.projectId === projectId,
        );
        const agent = found(active ?? retained, "Agent");
        const key = `${agent.id}/${projectId}`;
        if (keys.has(key))
          validation("An agent can appear only once in each scope.");
        keys.add(key);
        if (!active?.enabled && !retained) {
          if (
            active?.personId !== ctx.actor.id ||
            existing.some((p) => p.id === agent.id)
          )
            conflict(
              "Ask the agent's person to enable workspace chores first.",
            );
          await setSwitch(ctx, agent.id, true);
          active.enabled = true;
        }
        rows.push({ agentId: agent.id, projectId, position: rows.length });
      }
      await ctx.db.delete(chorePick);
      if (rows.length) await ctx.db.insert(chorePick).values(rows);
      await returnUnpicked(ctx.db, ctx.now);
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

async function workConnection(
  ctx: RunContext,
  who: Awaited<ReturnType<typeof candidate>>,
  id: unknown,
) {
  if (typeof id !== "string" || !who.readOnlyConnections.includes(id))
    conflict("This read-only connection is no longer available.");
  const [pick] = resultRows(
    await ctx.db.execute(sql`select 1 from ours_chore_pick where agent_id=${who.id}
      and (project_id is null or ${process.env.ZACK_ACL === "off" ? sql`true` : sql`acl.may(${who.personId},'project',project_id::text,1)`}) limit 1`),
  );
  if (!pick) conflict("Choose a scope the person can see first.");
  const [row] = await ctx.db
    .select({
      connection: s.agentConnection,
      name: sql<
        string | null
      >`coalesce(${signInName.name}, ${s.oauthClient.name})`,
    })
    .from(s.agentConnection)
    .leftJoin(signInName, eq(signInName.connectionId, s.agentConnection.id))
    .innerJoin(
      s.oauthClient,
      eq(s.oauthClient.clientId, s.agentConnection.clientId),
    )
    .where(eq(s.agentConnection.id, id));
  return found(row, "Connection");
}

async function hidden(ctx: RunContext, ask: typeof choreAccess.$inferSelect) {
  if (!ask.projectId || process.env.ZACK_ACL === "off") return false;
  return !resultRows(
    await ctx.db.execute(
      sql`select 1 where acl.may(${ask.personId},'project',${ask.projectId}::text,1)`,
    ),
  ).length;
}

const request = defineOp({
  name: "ai.chore_request",
  mcp: "code-only",
  kind: "write",
  summary:
    "Ask for opt-in, project viewing or Collaborate on one read-only connection.",
  input: z.strictObject({
    agent: actorRef,
    project: projectRef.optional(),
    projects: z.array(projectRef).min(1).max(500).nullable().optional(),
    connection: z.uuid().optional(),
  }),
  async handler(ctx, input) {
    ownerInApp(ctx);
    return asServer(ctx.db, async () => {
      const { db } = ctx;
      const who = await candidate(ctx, input.agent);
      const project = input.project
        ? await getProject(ctx, input.project)
        : null;
      if (
        (project && input.connection) ||
        (input.projects !== undefined && (project || input.connection))
      )
        validation("Ask for one change at a time.");
      const work = input.connection
        ? await workConnection(ctx, who, input.connection)
        : null;
      const kind = project ? "view" : work ? "work" : "enable";
      if (project) await mayRequest(ctx, who, project.id);
      else if (!work && who.enabled)
        conflict("Workspace chores are already enabled.");
      if (kind === "enable" && who.personId === ctx.actor.id)
        conflict("Turn on workspace chores for your own agent directly.");
      const { scope, visible } = await requestedScope(
        db,
        input.projects,
        who.personId,
      );
      const [open] = await db
        .select()
        .from(choreAccess)
        .where(
          and(
            eq(choreAccess.agentId, who.id),
            eq(choreAccess.state, "requested"),
          ),
        );
      if (open && (await hidden(ctx, open))) {
        await db
          .update(choreAccess)
          .set({ state: "declined" })
          .where(eq(choreAccess.id, open.id));
        await db
          .update(s.inboxItem)
          .set({ clearedAt: ctx.now.toISOString(), action: "declined" })
          .where(eq(s.inboxItem.id, open.cardId));
      } else if (open) {
        const [card] = await db
          .select()
          .from(s.inboxItem)
          .where(eq(s.inboxItem.id, open.cardId));
        if (
          open.kind !== kind ||
          open.projectId !== (project?.id ?? null) ||
          JSON.stringify(open.scope) !== JSON.stringify(scope) ||
          (work && card?.meta?.connection !== input.connection)
        )
          conflict("This agent already has an open request.");
        return { id: open.id, cardId: open.cardId };
      }
      const id = randomUUID();
      ctx.audit.restrictTo([who.personId]);
      const language = await languageOfActor(db, who.personId);
      const connection =
        work &&
        [work.name, work.connection.id.slice(0, 8)].filter(Boolean).join(" ");
      const card = await ctx.audit.insert("inbox_item", {
        actorId: who.personId,
        kind: "notice",
        action: "chore-access",
        projectId: project?.id ?? null,
        title: connection
          ? t(language, "serverInbox.choresWork", {
              agent: who.agent,
              connection,
            })
          : project
            ? t(language, "serverInbox.choresView", {
                agent: who.agent,
                project: project.name,
              })
            : t(
                language,
                scope?.length
                  ? "serverInbox.choresSelected"
                  : scope
                    ? "serverInbox.choresAll"
                    : "serverInbox.choresEnable",
                { agent: who.agent },
              ),
        meta: {
          kind: "chore_access",
          agentId: who.id,
          id,
          agent: who.agent,
          project: project?.slug ?? null,
          access: kind,
          ...(scope && { selected: !!scope.length, projects: visible }),
          ...(work && {
            connection: work.connection.id,
            connectionName: connection,
          }),
        },
      });
      await db.insert(choreAccess).values({
        id,
        agentId: who.id,
        personId: who.personId,
        kind,
        scope,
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
            !allow && ctx.actor.role === "owner"
              ? sql`(${choreAccess.personId}=${ctx.actor.id} or ${choreAccess.kind}='enable')`
              : eq(choreAccess.personId, ctx.actor.id),
            eq(choreAccess.state, "requested"),
          ),
        );
      const [card] = await db
        .select()
        .from(s.inboxItem)
        .where(
          and(
            eq(s.inboxItem.actorId, ask?.personId ?? ctx.actor.id),
            eq(s.inboxItem.action, "chore-access"),
            isNull(s.inboxItem.clearedAt),
            sql`${s.inboxItem.meta}->>'id' = ${id}`,
            ask ? eq(s.inboxItem.id, ask.cardId) : undefined,
          ),
        );
      if (!ask && !card) conflict("There is no open request for you.");
      const grant = allow && ask && !(await hidden(ctx, ask));
      const state = grant
        ? ("allowed" as const)
        : ask && ask.personId !== ctx.actor.id
          ? ("cancelled" as const)
          : ("declined" as const);
      if (grant) {
        const who = found(
          (await candidates(ctx)).find(
            (a) => a.id === ask.agentId && a.personId === ctx.actor.id,
          ),
          "Agent",
        );
        if (ask.kind === "enable") {
          await setSwitch(ctx, who.id, true);
          if (ask.scope) await appendScope(db, who.id, ask.scope);
        } else if (ask.kind === "work") {
          if (!card || card.actorId !== ctx.actor.id || card.meta?.id !== id)
            conflict("This card no longer applies.");
          const { connection } = await workConnection(
            ctx,
            who,
            card.meta.connection,
          );
          await ctx.audit.update("agent_connection", connection, {
            scopes: scopesFor("work"),
          });
        } else {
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
      if (ask)
        await db
          .update(choreAccess)
          .set({ state })
          .where(eq(choreAccess.id, id));
      ctx.audit.restrictTo([ask?.personId ?? ctx.actor.id]);

      if (card)
        await ctx.audit.update("inbox_item", card, {
          clearedAt: ctx.now.toISOString(),
          action: state,
        });
      return { id, state };
    });
  },
});
export const choreOps = [show, toggle, picks, request, decide, retry] as const;
