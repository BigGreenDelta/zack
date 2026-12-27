import { asc, eq, sql } from "drizzle-orm";
import { z } from "zod";
import { asServer } from "../acl/identity.ts";
import { inPerson } from "../acl/rights.ts";
import { isAiAuthor } from "../agent-name.ts";
import { resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import * as ours from "../db/schema-ours.ts";
import { conflict, forbidden, validation } from "../errors.ts";
import {
  type Actor,
  defineOp,
  type OpContext,
  type RunContext,
} from "./define.ts";
import { actorRef, getActor, getProject, projectRef } from "./fields.ts";
import { record } from "./groups.ts";

/** Which projects an agent may use: null for the same as its person. */
export const agentProjects = z
  .array(
    z.strictObject({
      project: projectRef,
      level: z.enum(["view", "edit"]).describe("View only, or edit too."),
    }),
  )
  .max(500)
  .nullable()
  .describe(
    "null: the agent sees what its person sees. A list: only these projects and their subprojects, never more than its person.",
  );

const enforced = () => process.env.ZACK_ACL !== "off";
const rank = { view: 1, edit: 2 } as const;

function person(ctx: OpContext) {
  if (!inPerson(ctx))
    forbidden(
      "Only a person, signed in to Zack, can see and change an agent's projects.",
      "Ask your human to change this under Agents in Zack.",
    );
}
/** An agent of the caller, or any agent for the workspace owner. */
async function agentOf(ctx: OpContext, handle: string) {
  const agent = await getActor(ctx, handle, false);
  if (agent.kind !== "agent") validation("Choose an agent.");
  if (agent.ownerId !== ctx.actor.id && ctx.actor.role !== "owner")
    forbidden("Choose one of your own agents.");
  return agent;
}

/** The agent's own level in every project, by the nearest of its rules. */
async function ownLevels(ctx: OpContext, agent: Actor) {
  const [set] = await ctx.db
    .select()
    .from(ours.agentSet)
    .where(eq(ours.agentSet.agentId, agent.id));
  const rows = resultRows<{ id: string; at: string; level: "view" | "edit" }>(
    await ctx.db.execute(
      sql`select distinct on (c.project_id) c.project_id as id, c.at, r.level from acl.chain() c
        join ours_agent_project r on r.project_id = c.at and r.agent_id = ${agent.id}
        order by c.project_id, c.depth`,
    ),
  );
  return {
    own: !!set,
    rows,
    levels: new Map(rows.map(({ id, level }) => [id, rank[level]])),
  };
}

/**
 * Stores what a person chose, in the transaction of the caller. Whose agent it
 * is decides: its person chooses freely (the rules never give more than the
 * person has), the workspace owner only takes away from another person's.
 */
export async function limitAgent(
  ctx: RunContext,
  agent: Actor,
  choice: z.output<typeof agentProjects>,
) {
  person(ctx);
  if (!enforced() && !choice) return;
  if (!enforced())
    conflict(
      "Hidden projects are switched off on this server, so an agent's projects cannot change.",
      "Remove ZACK_ACL=off from the server's settings and start it again.",
    );
  // Looked up as the caller: nobody names a project they cannot see.
  const chosen = new Map<string, { name: string; level: "view" | "edit" }>();
  for (const { project, level } of choice ?? []) {
    const { id, name } = await getProject(ctx, project);
    if (chosen.has(id)) validation(`${project} is in the list twice.`);
    chosen.set(id, { name, level });
  }
  await asServer(ctx.db, async () => {
    const before = await ownLevels(ctx, agent);
    if (!before.own && !choice) return;
    const rules = await ctx.db
      .select({
        id: ours.agentProject.projectId,
        level: ours.agentProject.level,
        name: s.project.name,
      })
      .from(ours.agentProject)
      .leftJoin(s.project, eq(s.project.id, ours.agentProject.projectId))
      .where(eq(ours.agentProject.agentId, agent.id));
    if (
      choice &&
      before.own &&
      rules.length === chosen.size &&
      rules.every(({ id, level }) => chosen.get(id)?.level === level)
    )
      return;
    await ctx.db
      .delete(ours.agentSet)
      .where(eq(ours.agentSet.agentId, agent.id));
    if (choice) {
      await ctx.db.insert(ours.agentSet).values({ agentId: agent.id });
      if (chosen.size)
        await ctx.db.insert(ours.agentProject).values(
          [...chosen].map(([projectId, { level }]) => ({
            agentId: agent.id,
            projectId,
            level,
          })),
        );
    }
    if (agent.ownerId !== ctx.actor.id && before.own) {
      const after = await ownLevels(ctx, agent);
      if (
        !after.own ||
        [...after.levels].some(
          ([id, level]) => level > (before.levels.get(id) ?? 0),
        )
      )
        forbidden(
          "You can only take projects away from another person's agent.",
          "Its person can give it more.",
        );
    }
    // One entry per project, so the history follows who may see each of them.
    const old = new Map(rules.map((rule) => [rule.id, rule]));
    const side = (rule?: { name: string | null; level: string }) =>
      rule
        ? { agent: agent.handle, project: rule.name, level: rule.level }
        : null;
    await record(
      ctx,
      "access.limit",
      [
        {
          entity: "actor",
          id: agent.id,
          before: { agent: agent.handle, own: before.own },
          after: {
            agent: agent.handle,
            own: !!choice,
            projects: [...chosen.values()].map(({ name }) => name),
          },
        },
        ...[...new Set([...old.keys(), ...chosen.keys()])].map((id) => ({
          entity: "project" as const,
          id,
          before: side(old.get(id)),
          after: side(chosen.get(id)),
        })),
      ],
      agent.ownerId ? [agent.ownerId] : [],
    );
  });
}

const projects = defineOp({
  name: "access.projects",
  mcp: "code-only",
  summary:
    "People only. Show which projects one of my agents may use, and which I could give it. Without agent: for a new one.",
  kind: "read",
  positional: ["agent"],
  input: z.strictObject({
    agent: actorRef.optional().describe("One of my agents."),
  }),
  async handler(ctx, input) {
    person(ctx);
    const agent = input.agent ? await agentOf(ctx, input.agent) : undefined;
    const mine = !agent || agent.ownerId === ctx.actor.id;
    // Read as the caller, so a project they cannot see is not in it.
    const visible = await ctx.db
      .select({
        id: s.project.id,
        slug: s.project.slug,
        name: s.project.name,
        parentId: s.project.parentId,
        archived: sql<boolean>`${s.project.archivedAt} is not null`,
      })
      .from(s.project)
      .orderBy(asc(s.project.sort), asc(s.project.name));
    const { own, rules, most } = await asServer(ctx.db, async () => {
      const on = enforced();
      // What the agent could have at most: its person's rights, and for the
      // workspace owner with another person's agent what it has now.
      const levels = on
        ? resultRows<{ id: string; level: number }>(
            await ctx.db.execute(
              sql`select project_id as id, level from acl.levels(${mine ? ctx.actor.id : agent?.id}::uuid)`,
            ),
          )
        : [];
      const set = agent ? await ownLevels(ctx, agent) : undefined;
      return {
        own: !!set?.own,
        rules: set?.rows ?? [],
        most: new Map(
          on
            ? levels.map(({ id, level }) => [id, level])
            : visible.map(({ id }) => [id, 2]),
        ),
      };
    });
    const bySlug = new Map(visible.map(({ id, slug }) => [id, slug]));
    const owner = agent?.ownerId
      ? await ctx.db.query.actor.findFirst({
          columns: { name: true },
          where: eq(s.actor.id, agent.ownerId),
        })
      : undefined;
    return {
      /** False on a server started with ZACK_ACL=off: nothing can change. */
      enforced: enforced(),
      agent: agent?.handle ?? null,
      /** Its person, when that is somebody else: it can only get less. */
      person: mine ? null : (owner?.name ?? null),
      /** null: the same as its person. */
      chosen: own
        ? visible.flatMap(({ id, slug, parentId }) => {
            const rule = rules.find((rule) => rule.id === id);
            // Its own rule, or one of a project above that the person no
            // longer sees: then the topmost subproject in sight stands for it.
            return rule &&
              (rule.at === id ||
                (!bySlug.has(rule.at) && !(parentId && bySlug.has(parentId))))
              ? [{ project: slug, level: rule.level }]
              : [];
          })
        : null,
      projects: visible.flatMap(({ id, parentId, ...project }) => {
        const level = most.get(id) ?? 0;
        return level
          ? [
              {
                ...project,
                parent: (parentId && bySlug.get(parentId)) || null,
                most: level > 1 ? ("edit" as const) : ("view" as const),
              },
            ]
          : [];
      }),
    };
  },
});

const limit = defineOp({
  name: "access.limit",
  mcp: "code-only",
  summary:
    "People only. Choose which projects one of my agents may use. A workspace owner can take projects away from anybody's agent. Works at once.",
  kind: "write",
  positional: ["agent"],
  input: z.strictObject({ agent: actorRef, projects: agentProjects }),
  async handler(ctx, input) {
    person(ctx);
    const agent = await agentOf(ctx, input.agent);
    if (isAiAuthor(agent)) forbidden("This actor cannot be edited.");
    await limitAgent(ctx, agent, input.projects);
    return { agent: agent.handle, projects: input.projects };
  },
});

export const agentProjectOps = [projects, limit] as const;
