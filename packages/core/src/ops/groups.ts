import { and, asc, eq, inArray, isNull, or, sql } from "drizzle-orm";
import { z } from "zod";
import {
  openToEveryone,
  ownerInPerson,
  workspaceOwners,
} from "../acl/rights.ts";
import { resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import * as ours from "../db/schema-ours.ts";
import { conflict, forbidden, OpError } from "../errors.ts";
import { fieldLimits } from "../text-limits.ts";
import { defineOp, type RunContext } from "./define.ts";
import { actorRef, getActor, getProject, projectRef } from "./fields.ts";

type Group = typeof ours.group.$inferSelect;
type Level = "none" | "view" | "edit";

const groupRef = z.string().trim().min(1).max(80).describe("Group name or ID.");
const groupName = z
  .string()
  .trim()
  .min(1)
  .max(fieldLimits.groupName)
  .describe("Group name, unique in the workspace.");

const enforced = () => process.env.ZACK_ACL !== "off";

function ownerOnly(ctx: RunContext) {
  if (!ownerInPerson(ctx))
    forbidden(
      "Only a workspace owner can see and change groups, in person.",
      "Ask a workspace owner to do this in Zack under Settings, Groups.",
    );
}
/** A rule made while the rules are off would close nothing. */
function mayChange(ctx: RunContext) {
  ownerOnly(ctx);
  if (!enforced())
    conflict(
      "Hidden projects are switched off on this server, so groups cannot change.",
      "Remove ZACK_ACL=off from the server's settings and start it again.",
    );
}

async function getGroup(ctx: RunContext, ref: string): Promise<Group> {
  const rows = await ctx.db.select().from(ours.group);
  const row =
    rows.find(({ id }) => id === ref) ??
    rows.find(({ name }) => name.toLowerCase() === ref.toLowerCase());
  if (row) return row;
  throw new OpError(
    "not_found",
    "Group not found.",
    rows.length
      ? `Groups: ${rows.map(({ name }) => name).join(", ")}.`
      : "There are no groups yet. Create one with group.create.",
  );
}

async function freeName(ctx: RunContext, name: string, except?: string) {
  const rows = await ctx.db.select().from(ours.group);
  if (
    rows.some(
      (row) =>
        row.id !== except && row.name.toLowerCase() === name.toLowerCase(),
    )
  )
    conflict(`There is already a group named ${name}.`);
}

type Side = Record<string, unknown> | null;
type Entry = {
  entity: "workspace_settings" | "actor" | "project";
  id: string;
  before: Side;
  after: Side;
};
/**
 * The history entry, for workspace owners only, and whom it concerns (`also`).
 * Our tables are not among the author's audited ones, so it is written here;
 * "irreversible" keeps history.revert away from it.
 */
export async function record(
  ctx: RunContext,
  op: keyof typeof summaries,
  entries: Entry[],
  also: string[] = [],
) {
  const owners = [...new Set([...(await workspaceOwners(ctx.db)), ...also])];
  const [first] = entries;
  const [row] = await ctx.db
    .insert(s.event)
    .values({
      at: ctx.now.toISOString(),
      actorId: ctx.actor.id,
      via: ctx.via,
      op,
      entity: first.entity,
      entityId: first.id,
      before: first.before,
      after: first.after,
      changes: entries.map((entry) => ({ ...entry, irreversible: true })),
      summary: summaries[op],
      audience: owners,
    })
    .returning({ id: s.event.id });
  ctx.audit.eventIds.push(row.id);
  ctx.audit.events.push({
    entity: first.entity,
    id: first.id,
    op,
    actorId: ctx.actor.id,
    audience: owners,
  });
}
const summaries = {
  "group.create": "Created a group.",
  "group.rename": "Renamed a group.",
  "group.delete": "Deleted a group.",
  "group.member": "Changed who is in a group.",
  "group.project": "Changed what a group may do in a project.",
  "access.limit": "Changed which projects an agent may use.",
};

const publicGroup = ({ id, name }: Group) => ({ id, name });

const list = defineOp({
  name: "group.list",
  mcp: "code-only",
  summary:
    "Workspace owner only. List groups with their members, and which group may see or edit which project.",
  kind: "read",
  input: z.strictObject({}),
  async handler(ctx) {
    ownerOnly(ctx);
    const [groups, members, rules, projects, people] = await Promise.all([
      ctx.db.select().from(ours.group).orderBy(asc(ours.group.createdAt)),
      ctx.db
        .select({ groupId: ours.groupMember.groupId, handle: s.actor.handle })
        .from(ours.groupMember)
        .innerJoin(s.actor, eq(s.actor.id, ours.groupMember.actorId))
        .where(isNull(s.actor.removedAt))
        .orderBy(asc(s.actor.name)),
      ctx.db.select().from(ours.groupProject),
      ctx.db
        .select({
          id: s.project.id,
          slug: s.project.slug,
          name: s.project.name,
          parentId: s.project.parentId,
          archived: sql<boolean>`${s.project.archivedAt} is not null`,
        })
        .from(s.project)
        .orderBy(asc(s.project.sort), asc(s.project.name)),
      ctx.db
        .select({
          handle: s.actor.handle,
          name: s.actor.name,
          owner: sql<boolean>`${s.actor.role} = 'owner'`,
          /** Only listed while in a group: can be taken out, not put in. */
          disabled: sql<boolean>`${s.actor.disabledAt} is not null`,
        })
        .from(s.actor)
        .where(
          and(
            eq(s.actor.kind, "human"),
            isNull(s.actor.removedAt),
            or(
              isNull(s.actor.disabledAt),
              inArray(
                s.actor.id,
                ctx.db
                  .select({ id: ours.groupMember.actorId })
                  .from(ours.groupMember),
              ),
            ),
          ),
        )
        .orderBy(asc(s.actor.name)),
    ]);
    const byId = new Map(projects.map((project) => [project.id, project]));
    return {
      /** False on a server started with ZACK_ACL=off: nothing is hidden. */
      enforced: enforced(),
      people,
      groups: groups.map((group) => ({
        ...publicGroup(group),
        members: members
          .filter(({ groupId }) => groupId === group.id)
          .map(({ handle }) => handle),
        projects: rules.flatMap(({ groupId, projectId, level }) => {
          const project = byId.get(projectId);
          return groupId === group.id && project
            ? [{ slug: project.slug, level }]
            : [];
        }),
      })),
      projects: projects.map(({ id: _id, parentId, ...project }) => ({
        ...project,
        parent: (parentId && byId.get(parentId)?.slug) || null,
      })),
    };
  },
});

const create = defineOp({
  name: "group.create",
  mcp: "code-only",
  summary:
    "Workspace owner only. Create a group of people. It closes nothing until it gets a project.",
  kind: "write",
  positional: ["name"],
  input: z.strictObject({ name: groupName }),
  async handler(ctx, { name }) {
    mayChange(ctx);
    await freeName(ctx, name);
    const [group] = await ctx.db
      .insert(ours.group)
      .values({ name })
      .returning();
    await record(ctx, "group.create", [
      {
        entity: "workspace_settings",
        id: group.id,
        before: null,
        after: { group: name },
      },
    ]);
    return publicGroup(group);
  },
});

const rename = defineOp({
  name: "group.rename",
  mcp: "code-only",
  summary: "Workspace owner only. Rename a group.",
  kind: "write",
  positional: ["group", "name"],
  input: z.strictObject({ group: groupRef, name: groupName }),
  async handler(ctx, input) {
    mayChange(ctx);
    const group = await getGroup(ctx, input.group);
    if (group.name === input.name) return publicGroup(group);
    await freeName(ctx, input.name, group.id);
    const [renamed] = await ctx.db
      .update(ours.group)
      .set({ name: input.name })
      .where(eq(ours.group.id, group.id))
      .returning();
    await record(ctx, "group.rename", [
      {
        entity: "workspace_settings",
        id: group.id,
        before: { group: group.name },
        after: { group: renamed.name },
      },
    ]);
    return publicGroup(renamed);
  },
});

const remove = defineOp({
  name: "group.delete",
  mcp: "code-only",
  summary:
    "Workspace owner only. Delete a group. A project that no other group has becomes visible to everyone: such a call is refused, names the projects, and works when repeated with openToEveryone=true.",
  kind: "destructive",
  positional: ["group"],
  input: z.strictObject({ group: groupRef, openToEveryone }),
  async handler(ctx, input) {
    mayChange(ctx);
    const group = await getGroup(ctx, input.group);
    const projects = await ctx.db
      .select({
        id: ours.groupProject.projectId,
        level: ours.groupProject.level,
        name: s.project.name,
      })
      .from(ours.groupProject)
      .leftJoin(s.project, eq(s.project.id, ours.groupProject.projectId))
      .where(eq(ours.groupProject.groupId, group.id));
    await ctx.db.delete(ours.group).where(eq(ours.group.id, group.id));
    await record(ctx, "group.delete", [
      {
        entity: "workspace_settings",
        id: group.id,
        before: { group: group.name },
        after: null,
      },
      ...projects.map(({ id, level, name }) => ({
        entity: "project" as const,
        id,
        before: { group: group.name, project: name, level },
        after: null,
      })),
    ]);
    return publicGroup(group);
  },
});

const member = defineOp({
  name: "group.member",
  mcp: "code-only",
  summary:
    "Workspace owner only. Put a person into a group, or take them out. Their agents follow.",
  kind: "write",
  positional: ["group", "person", "member"],
  input: z.strictObject({
    group: groupRef,
    person: actorRef,
    member: z.boolean().describe("true: in the group. false: not in it."),
  }),
  async handler(ctx, input) {
    mayChange(ctx);
    const group = await getGroup(ctx, input.group);
    // Out of a group also goes who may no longer sign in.
    const person = await getActor(ctx, input.person, input.member);
    if (person.kind !== "human")
      throw new OpError(
        "validation",
        "Only people can be in a group.",
        "An agent sees what its person sees.",
      );
    const row = { groupId: group.id, actorId: person.id };
    const changed = input.member
      ? await ctx.db
          .insert(ours.groupMember)
          .values(row)
          .onConflictDoNothing()
          .returning()
      : await ctx.db
          .delete(ours.groupMember)
          .where(
            and(
              eq(ours.groupMember.groupId, group.id),
              eq(ours.groupMember.actorId, person.id),
            ),
          )
          .returning();
    if (changed.length) {
      const state = { group: group.name, person: person.name };
      await record(ctx, "group.member", [
        {
          entity: "actor",
          id: person.id,
          before: input.member ? null : state,
          after: input.member ? state : null,
        },
      ]);
    }
    return {
      group: group.name,
      person: person.handle,
      member: input.member,
    };
  },
});

const project = defineOp({
  name: "group.project",
  mcp: "code-only",
  summary:
    "Workspace owner only. Let a group view or edit a project, or none to take it away. The first group closes the project and its subprojects to everyone else. Taking the last one away opens it again: such a call is refused, names the projects, and works when repeated with openToEveryone=true.",
  kind: "write",
  positional: ["group", "project", "level"],
  input: z.strictObject({
    group: groupRef,
    project: projectRef,
    more: z
      .array(projectRef)
      .max(500)
      .optional()
      .describe(
        "More projects that get the same level, all or none. A subproject without groups of its own is left to a project above it that is in the call too.",
      ),
    level: z
      .enum(["none", "view", "edit"])
      .describe("What the group may do in the project."),
    keepOthers: z
      .boolean()
      .optional()
      .describe(
        "true: a subproject that followed its parent keeps what the other groups had there. Otherwise its own groups replace them.",
      ),
    openToEveryone,
  }),
  async handler(ctx, input) {
    mayChange(ctx);
    const group = await getGroup(ctx, input.group);
    const target = await getProject(ctx, input.project);
    const targets = new Map([[target.id, target]]);
    for (const slug of new Set(input.more)) {
      const more = await getProject(ctx, slug);
      targets.set(more.id, more);
    }
    // Everything is worked out from how it was before the call.
    const rules = await ctx.db
      .select({
        projectId: ours.groupProject.projectId,
        groupId: ours.groupProject.groupId,
        level: ours.groupProject.level,
        name: ours.group.name,
      })
      .from(ours.groupProject)
      .innerJoin(ours.group, eq(ours.group.id, ours.groupProject.groupId));
    const ruled = new Set(rules.map(({ projectId }) => projectId));
    const state = (group: string, project: string, level: Level) => ({
      group,
      project,
      level,
    });
    const entries: Entry[][] = [];
    for (const target of targets.values()) {
      const parent = ruled.has(target.id) ? null : target.parentId;
      // It follows a project of this call. Groups of its own would cut it off
      // and take it away from the other groups of that project.
      if (parent && targets.has(parent)) continue;
      const kept = input.keepOthers
        ? rules.filter(
            (rule) => rule.projectId === parent && rule.groupId !== group.id,
          )
        : [];
      const level = (project: string | null) =>
        rules.find(
          (rule) => rule.projectId === project && rule.groupId === group.id,
        )?.level;
      const own = level(target.id);
      if ((own ?? "none") === input.level && !kept.length) continue;
      if (kept.length)
        await ctx.db
          .insert(ours.groupProject)
          .values(
            kept.map(({ groupId, level }) => ({
              groupId,
              projectId: target.id,
              level,
            })),
          )
          .onConflictDoNothing();
      if (input.level === "none")
        await ctx.db
          .delete(ours.groupProject)
          .where(
            and(
              eq(ours.groupProject.groupId, group.id),
              eq(ours.groupProject.projectId, target.id),
            ),
          );
      else
        await ctx.db
          .insert(ours.groupProject)
          .values({
            groupId: group.id,
            projectId: target.id,
            level: input.level,
          })
          .onConflictDoUpdate({
            target: [ours.groupProject.groupId, ours.groupProject.projectId],
            set: { level: input.level },
          });
      const before =
        own ?? (input.keepOthers ? level(parent) : undefined) ?? "none";
      entries.push([
        {
          entity: "project",
          id: target.id,
          before: state(group.name, target.name, before),
          after: state(group.name, target.name, input.level),
        },
        ...kept.map(({ name, level }) => ({
          entity: "project" as const,
          id: target.id,
          before: null,
          after: state(name, target.name, level),
        })),
      ]);
    }
    // One entry per project, so each one's history tells of it.
    for (const entry of entries) await record(ctx, "group.project", entry);
    return { group: group.name, project: target.slug, level: input.level };
  },
});

const explain = defineOp({
  name: "access.explain",
  mcp: "code-only",
  summary:
    "Workspace owner only. Say who can see a project and why: open to everyone, through a group, or as a workspace owner.",
  kind: "read",
  positional: ["project"],
  input: z.strictObject({ project: projectRef }),
  async handler(ctx, input) {
    ownerOnly(ctx);
    const target = await getProject(ctx, input.project);
    const everyone = { project: target.slug, open: true, closedBy: null };
    if (!enforced()) return { ...everyone, groups: [], people: [] };
    const [rule] = resultRows<{ slug: string; name: string; id: string }>(
      await ctx.db.execute(
        sql`select p.id, p.slug, p.name from acl.ruled() r join project p on p.id = r.at where r.project_id = ${target.id}`,
      ),
    );
    const groups = rule
      ? await ctx.db
          .select({
            id: ours.group.id,
            name: ours.group.name,
            level: ours.groupProject.level,
          })
          .from(ours.groupProject)
          .innerJoin(ours.group, eq(ours.group.id, ours.groupProject.groupId))
          .where(eq(ours.groupProject.projectId, rule.id))
          .orderBy(asc(ours.group.createdAt))
      : [];
    const members = await ctx.db.select().from(ours.groupMember);
    const levels = resultRows<{
      id: string;
      handle: string;
      name: string;
      kind: "human" | "agent";
      role: string;
      person: string | null;
      level: number;
    }>(
      await ctx.db.execute(
        // An agent without projects of its own sees what its person sees.
        sql`select a.id, a.handle, a.name, a.kind, a.role, o.handle as person, l.level
          from actor a left join actor o on o.id = a.owner_id
          cross join lateral (select level from acl.levels(a.id) where project_id = ${target.id}) l
          where a.disabled_at is null and a.removed_at is null
            and (a.kind = 'human' or exists (select 1 from ours_agent_set x where x.agent_id = a.id))
          order by a.kind desc, a.name`,
      ),
    );
    return {
      project: target.slug,
      /** Nobody is kept out: no group has this project or one above it. */
      open: !rule,
      /** The project whose groups count here: this one, or one above it. */
      closedBy: rule ? { slug: rule.slug, name: rule.name } : null,
      groups: groups.map(({ name, level }) => ({ name, level })),
      people: levels.map((actor) => ({
        handle: actor.handle,
        name: actor.name,
        kind: actor.kind,
        level: (["none", "view", "edit"] as const)[actor.level],
        why:
          actor.kind === "agent"
            ? ("own projects" as const)
            : actor.role === "owner"
              ? ("owner" as const)
              : rule
                ? ("groups" as const)
                : ("open" as const),
        groups: groups
          .filter((group) =>
            members.some(
              (row) => row.groupId === group.id && row.actorId === actor.id,
            ),
          )
          .map(({ name }) => name),
        ...(actor.person ? { person: actor.person } : {}),
      })),
    };
  },
});

const sees = defineOp({
  name: "access.sees",
  mcp: "code-only",
  summary:
    "Workspace owner only. List what one person or agent sees: every project with its level (none, view or edit) and why.",
  kind: "read",
  positional: ["actor"],
  input: z.strictObject({ actor: actorRef }),
  async handler(ctx, input) {
    ownerOnly(ctx);
    const actor = await getActor(ctx, input.actor);
    // An agent has the rights of its person, or fewer.
    const person =
      actor.kind === "agent" && actor.ownerId
        ? await ctx.db.query.actor.findFirst({
            where: eq(s.actor.id, actor.ownerId),
          })
        : actor;
    const on = enforced();
    const [projects, levels, ruled, rules, members, own] = await Promise.all([
      ctx.db
        .select({
          id: s.project.id,
          slug: s.project.slug,
          name: s.project.name,
          parentId: s.project.parentId,
          archived: sql<boolean>`${s.project.archivedAt} is not null`,
        })
        .from(s.project)
        .orderBy(asc(s.project.sort), asc(s.project.name)),
      // The rules themselves say it, nothing is worked out again here.
      on
        ? ctx.db
            .execute(
              sql`select project_id as id, level from acl.levels(${actor.id}::uuid)`,
            )
            .then(resultRows<{ id: string; level: number }>)
        : [],
      on
        ? ctx.db
            .execute(sql`select project_id as id, at from acl.ruled()`)
            .then(resultRows<{ id: string; at: string }>)
        : [],
      ctx.db
        .select({ projectId: ours.groupProject.projectId, group: ours.group })
        .from(ours.groupProject)
        .innerJoin(ours.group, eq(ours.group.id, ours.groupProject.groupId))
        .orderBy(asc(ours.group.createdAt)),
      ctx.db
        .select({ groupId: ours.groupMember.groupId })
        .from(ours.groupMember)
        .where(eq(ours.groupMember.actorId, person?.id ?? actor.id)),
      on
        ? ctx.db
            .select()
            .from(ours.agentSet)
            .where(eq(ours.agentSet.agentId, actor.id))
        : [],
    ]);
    const byId = new Map(projects.map((project) => [project.id, project]));
    const level = new Map(levels.map((row) => [row.id, row.level]));
    const at = new Map(ruled.map((row) => [row.id, row.at]));
    const mine = new Set(members.map(({ groupId }) => groupId));
    return {
      actor: { handle: actor.handle, name: actor.name, kind: actor.kind },
      /** Whose rights an agent has. */
      person: actor.kind === "agent" ? (person?.name ?? null) : null,
      /** An agent with projects of its own sees only those. */
      own: own.length > 0,
      projects: projects.map(({ id, parentId, ...project }) => {
        const rule = at.get(id);
        return {
          ...project,
          parent: (parentId && byId.get(parentId)?.slug) || null,
          level: (["none", "view", "edit"] as const)[
            on ? (level.get(id) ?? 0) : 2
          ],
          /** Why its person may see it, or may not. */
          why: !rule
            ? ("open" as const)
            : person?.kind === "human" && person.role === "owner"
              ? ("owner" as const)
              : ("groups" as const),
          /** The groups of that person that have it. */
          groups: rules
            .filter(
              ({ projectId, group }) =>
                projectId === rule && mine.has(group.id),
            )
            .map(({ group }) => group.name),
        };
      }),
    };
  },
});

export const groupOps = [
  list,
  create,
  rename,
  remove,
  member,
  project,
  explain,
  sees,
] as const;
