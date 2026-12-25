import { and, asc, eq, inArray, isNull, or, sql } from "drizzle-orm";
import { z } from "zod";
import { asServer } from "../acl/identity.ts";
import {
  type Level,
  levelNames,
  settingsOf,
  whoSees,
} from "../acl/levels.ts";
import {
  inPerson,
  openToEveryone,
  ownerInPerson,
  workspaceOwners,
} from "../acl/rights.ts";
import { needsLevel } from "../acl/words.ts";
import { resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import * as ours from "../db/schema-ours.ts";
import { conflict, forbidden, OpError } from "../errors.ts";
import { fieldLimits } from "../text-limits.ts";
import { defineOp, type RunContext } from "./define.ts";
import { actorRef, getActor, getProject, projectRef } from "./fields.ts";

type Group = typeof ours.group.$inferSelect;

const groupRef = z.string().trim().min(1).max(80).describe("Group name or ID.");
const groupName = z
  .string()
  .trim()
  .min(1)
  .max(fieldLimits.groupName)
  .refine(
    (name) => !["everyone", "alle"].includes(name.toLowerCase()),
    "This name belongs to the built-in group Everyone.",
  )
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

/**
 * What a project's groups may do is for its Admin too, a person: nobody's
 * agent, whatever level it has. Returns whether it is the workspace owner.
 */
async function maySetLevels(ctx: RunContext, project: string) {
  if (ownerInPerson(ctx)) return true;
  if (!inPerson(ctx))
    forbidden(
      "Only a person can see and change who may do what in a project, signed in to Zack.",
      "Ask an Admin of the project or a workspace owner to do this in Zack.",
    );
  if ((await levelIn(ctx, ctx.actor.id, project)) < 3)
    throw needsLevel("admin", ctx.actor);
  return false;
}
async function levelIn(ctx: RunContext, who: string, project: string) {
  const [row] = resultRows<{ level: number }>(
    await ctx.db.execute(
      sql`select level from acl.levels(${who}::uuid) where project_id = ${project}`,
    ),
  );
  return row?.level ?? 0;
}

/** Everyone keeps its place and its members: they are all people here. */
function notBuiltIn(group: Group) {
  if (group.id === ours.everyoneId)
    conflict(
      "Everyone is built in: it cannot be renamed or deleted, and every person is in it.",
      "Make another group for some of the people.",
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
/** Everyone first, then the oldest. */
const inOrder = [
  sql`${ours.group.id} = ${ours.everyoneId} desc`,
  asc(ours.group.createdAt),
];

const list = defineOp({
  name: "group.list",
  mcp: "code-only",
  summary:
    "Workspace owner only. List groups with their members, and what each may do in which project. The first one, Everyone, is built in.",
  kind: "read",
  input: z.strictObject({}),
  async handler(ctx) {
    ownerOnly(ctx);
    const [groups, members, rules, projects, people] = await Promise.all([
      ctx.db
        .select()
        .from(ours.group)
        .orderBy(...inOrder),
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
        /** Everyone: its name and members are fixed, and it never gets admin. */
        builtIn: group.id === ours.everyoneId,
        members:
          group.id === ours.everyoneId
            ? people
                .filter(({ disabled }) => !disabled)
                .map(({ handle }) => handle)
            : members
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
    "Workspace owner only. Create a group of people. It sees nothing more until it gets a level in a project.",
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
    notBuiltIn(group);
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
    "Workspace owner only. Delete a group. Its people lose what only this group gave them. A subproject left without a setting of its own follows its parent; if Everyone sees that one, the call is refused, names the projects, and works when repeated with openToEveryone=true.",
  kind: "destructive",
  positional: ["group"],
  input: z.strictObject({ group: groupRef, openToEveryone }),
  async handler(ctx, input) {
    mayChange(ctx);
    const group = await getGroup(ctx, input.group);
    notBuiltIn(group);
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
    notBuiltIn(group);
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
    "For a workspace owner, or a person with admin in the project: set what a group may do there. Everyone is the built-in group of all people; with none, only the other groups and the owner see the project. A subproject follows its parent until it has a level of its own; those then replace the parent's. Only the owner can let Everyone into a hidden project: such a call is refused, names the projects, and works when repeated with openToEveryone=true.",
  kind: "write",
  positional: ["group", "project", "level"],
  input: z.strictObject({
    group: groupRef,
    project: projectRef,
    level: z
      .enum([...levelNames, "parent"])
      .describe(
        "none, view, edit, or admin (not for Everyone). parent: take this group's own level off a subproject.",
      ),
    openToEveryone,
  }),
  async handler(ctx, input) {
    if (!enforced()) mayChange(ctx);
    // Looked up as the caller: nobody names a project they cannot see.
    const target = await getProject(ctx, input.project);
    return asServer(ctx.db, async () => {
      const owner = await maySetLevels(ctx, target.id);
      const group = await getGroup(ctx, input.group);
      const everyone = group.id === ours.everyoneId;
      if (everyone && input.level === "admin")
        throw new OpError(
          "validation",
          "Everyone has Edit at most.",
          "Give Admin to a group of people.",
        );
      if (input.level === "parent" && !target.parentId)
        throw new OpError(
          "validation",
          "Only a subproject can follow a parent.",
          "Choose none, view, edit or admin.",
        );
      const at = and(
        eq(ours.groupProject.groupId, group.id),
        eq(ours.groupProject.projectId, target.id),
      );
      const [row] = await ctx.db.select().from(ours.groupProject).where(at);
      const before: Level = row?.level ?? "none";
      // To hide a subproject whose parent Everyone sees, "none" is kept as a
      // setting of its own. Everywhere else no row says the same.
      const level =
        input.level === "parent" ||
        (input.level === "none" && !(everyone && target.parentId))
          ? null
          : input.level;
      if ((row?.level ?? null) !== level) {
        if (!level) await ctx.db.delete(ours.groupProject).where(at);
        else
          await ctx.db
            .insert(ours.groupProject)
            .values({ groupId: group.id, projectId: target.id, level })
            .onConflictDoUpdate({
              target: [ours.groupProject.groupId, ours.groupProject.projectId],
              set: { level },
            });
        if (!owner) await keepsAdmin(ctx, target.id);
        const state = (level: Level) => ({
          group: group.name,
          project: target.name,
          level,
        });
        await record(ctx, "group.project", [
          {
            entity: "project",
            id: target.id,
            before: state(before),
            after: state(level ?? "none"),
          },
        ]);
      }
      return {
        group: group.name,
        project: target.slug,
        level: input.level,
        visibility: await whoSees(ctx.db, target.id),
      };
    });
  },
});

/** An Admin leaves the project with a group that has Admin and people in it. */
async function keepsAdmin(ctx: RunContext, project: string) {
  const [row] = resultRows<{ kept: boolean }>(
    await ctx.db.execute(
      sql`select exists (select 1 from acl.ruled() u join ours_group_project r on r.project_id = u.at and r.level = 'admin'
        join ours_group_member m on m.group_id = r.group_id join actor a on a.id = m.actor_id and a.disabled_at is null and a.removed_at is null
        where u.project_id = ${project}) as kept`,
    ),
  );
  if (!row?.kept)
    forbidden(
      "This would leave the project without a group that has Admin.",
      "First give another group with people in it Admin here (in a subproject: your own group), or ask a workspace owner.",
    );
}

const explain = defineOp({
  name: "access.explain",
  mcp: "code-only",
  summary:
    "For a workspace owner, or a person with admin in the project: say who can do what in it and why: as everyone, through a group, or as a workspace owner. Also names the other groups it could be given to.",
  kind: "read",
  positional: ["project"],
  input: z.strictObject({ project: projectRef }),
  async handler(ctx, input) {
    if (!enforced()) {
      ownerOnly(ctx);
      const { slug } = await getProject(ctx, input.project);
      return {
        project: slug,
        open: true,
        everyone: "edit" as Level,
        closedBy: null,
        groups: [],
        otherGroups: [],
        people: [],
      };
    }
    const target = await getProject(ctx, input.project);
    const parent = target.parentId
      ? await ctx.db.query.project.findFirst({
          columns: { id: true, slug: true, name: true },
          where: eq(s.project.id, target.parentId),
        })
      : undefined;
    return asServer(ctx.db, async () => {
      await maySetLevels(ctx, target.id);
      const settings = await settingsOf(ctx.db, target.id);
      const all = await ctx.db
        .select()
        .from(ours.group)
        .orderBy(...inOrder);
      const everyone = settings.find((group) => group.everyone)?.level;
      const groups = settings.filter((group) => !group.everyone);
      const at = settings[0]?.at;
      const from = [target, parent].find((row) => row && row.id === at);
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
          // An agent without projects of its own sees what its person sees,
          // with edit at most unless its person is the workspace owner.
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
        /** Everyone sees it. */
        open: !!everyone && everyone !== "none",
        /** What Everyone may do: none, view or edit. */
        everyone: everyone ?? ("none" as Level),
        /** The project whose settings count here: this one or its parent; null: nothing is set, or the parent is out of the caller's sight. */
        closedBy: from ? { slug: from.slug, name: from.name } : null,
        groups: groups.map(({ name, level }) => ({ name, level })),
        /** The groups that have no level here. */
        otherGroups: all
          .filter(
            ({ id }) =>
              id !== ours.everyoneId && !groups.some((row) => row.id === id),
          )
          .map(({ name }) => name),
        people: levels.map((actor) => {
          const mine = groups.filter((group) =>
            members.some(
              (row) => row.groupId === group.id && row.actorId === actor.id,
            ),
          );
          const most = Math.max(
            0,
            ...mine.map(({ level }) => levelNames.indexOf(level)),
          );
          return {
            handle: actor.handle,
            name: actor.name,
            kind: actor.kind,
            level: levelNames[actor.level],
            why:
              actor.kind === "agent"
                ? ("own projects" as const)
                : actor.role === "owner"
                  ? ("owner" as const)
                  : actor.level && most < actor.level
                    ? ("open" as const)
                    : ("groups" as const),
            groups: mine.map(({ name }) => name),
            ...(actor.person ? { person: actor.person } : {}),
          };
        }),
      };
    });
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
] as const;
