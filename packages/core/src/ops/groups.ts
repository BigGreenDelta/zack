import { and, asc, eq, inArray, isNull, or, sql } from "drizzle-orm";
import { z } from "zod";
import { asServer } from "../acl/identity.ts";
import { type Level, levelNames, settingsOf, whoSees } from "../acl/levels.ts";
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
    "Workspace owner only. Delete a group. Its people lose what only this group gave them. A subproject where it was the only group does not follow its parent afterwards: it is closed, and named in the answer.",
  kind: "destructive",
  positional: ["group"],
  input: z.strictObject({ group: groupRef }),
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
    const closed = await closeOrphans(ctx, group.id);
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
      ...closed.map(({ id, name }) => ({
        entity: "project" as const,
        id,
        before: null,
        after: { group: "Everyone", project: name, level: "none" },
      })),
    ]);
    return {
      ...publicGroup(group),
      /** Subprojects that only the workspace owner sees now. */
      closed: closed.flatMap(({ slug, name }) =>
        slug && name ? [{ slug, name }] : [],
      ),
    };
  },
});

/**
 * Subprojects where this group has the only setting would follow their parent
 * without it, and let the parent's groups in: Everyone gets "none" there. One
 * that was deleted for good counts too, as undoing the deletion brings it back,
 * and one where Everyone had "none" already: only the owner sees it now.
 */
async function closeOrphans(ctx: RunContext, group: string) {
  return resultRows<{ id: string; slug: string | null; name: string | null }>(
    await ctx.db.execute(sql`with closed as (
        insert into ours_group_project (group_id, project_id, level)
        select ${ours.everyoneId}, r.project_id, 'none' from ours_group_project r
          left join project p on p.id = r.project_id left join ours_deleted_project d on d.id = r.project_id and p.id is null
          where r.group_id = ${group} and coalesce(p.parent_id, d.parent_id) is not null
            and not exists (select 1 from ours_group_project o where o.project_id = r.project_id and o.group_id <> r.group_id and o.level <> 'none')
        on conflict (group_id, project_id) do update set level = 'none'
        returning project_id
      ) select c.project_id as id, p.slug, p.name from closed c left join project p on p.id = c.project_id order by p.name`),
  );
}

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
    "For a workspace owner, or a person with admin in the project: set what a group may do there. Everyone is the built-in group of all people; with none, only the other groups and the owner see the project. A subproject follows its parent until any level is set in it, none too; its own levels then replace all of the parent's, and the answer names the groups that lose access by that (lostAccess). Only the owner can let Everyone into a hidden project: such a call is refused, names the projects, and works when repeated with openToEveryone=true.",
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
      .enum([...levelNames, "parent"])
      .describe(
        "none, view, edit, or admin (not for Everyone). parent: take this group's own level off a subproject; once no group has one there, it follows its parent again.",
      ),
    everyGroup: z
      .boolean()
      .optional()
      .describe(
        "true, with parent: take the levels of all groups off, so the subproject follows its parent again at once.",
      ),
    keepOthers: z
      .boolean()
      .optional()
      .describe(
        "true: a subproject that followed its parent keeps what the other groups had there. Otherwise its own levels replace them.",
      ),
    openToEveryone,
  }),
  async handler(ctx, input) {
    if (!enforced()) mayChange(ctx);
    // Looked up as the caller: nobody names a project they cannot see.
    const target = await getProject(ctx, input.project);
    const targets = new Map([[target.id, target]]);
    for (const slug of new Set(input.more)) {
      const more = await getProject(ctx, slug);
      targets.set(more.id, more);
    }
    return asServer(ctx.db, async () => {
      let owner = true;
      for (const id of targets.keys())
        owner = (await maySetLevels(ctx, id)) && owner;
      const group = await getGroup(ctx, input.group);
      if (group.id === ours.everyoneId && input.level === "admin")
        throw new OpError(
          "validation",
          "Everyone has Edit at most.",
          "Give Admin to a group of people.",
        );
      if (
        input.level === "parent" &&
        [...targets.values()].some(({ parentId }) => !parentId)
      )
        throw new OpError(
          "validation",
          "Only a subproject can follow a parent.",
          "Choose none, view, edit or admin.",
        );
      // Everything is worked out from how it was before the call.
      const rules = await ctx.db
        .select({
          projectId: ours.groupProject.projectId,
          groupId: ours.groupProject.groupId,
          level: ours.groupProject.level,
        })
        .from(ours.groupProject);
      const levelsOf = (project: string) =>
        new Map<string, Level>(
          rules
            .filter(({ projectId }) => projectId === project)
            .map(({ groupId, level }) => [groupId, level]),
        );
      const names = new Map(
        (await ctx.db.select().from(ours.group)).map(({ id, name }) => [
          id,
          name,
        ]),
      );
      const lostAccess = new Set<string>();
      let level: Level | "parent" = input.level;
      for (const project of targets.values()) {
        const was = levelsOf(project.id);
        const above = was.size ? null : project.parentId;
        const stateIn = (levels: typeof was, id: string) =>
          levels.get(id) ??
          (project.parentId && !levels.size ? "parent" : "none");
        // It follows a project of this call. Levels of its own would cut it
        // off and take it away from the other groups of that project.
        if (above && targets.has(above)) {
          if (project === target) level = "parent";
          continue;
        }
        const next =
          input.level === "parent" && input.everyGroup
            ? new Map<string, Level>()
            : ownLevels(
                above && input.keepOthers && input.level !== "parent"
                  ? levelsOf(above)
                  : was,
                group.id,
                input.level,
                !!project.parentId,
              );
        if (project === target) level = stateIn(next, group.id);
        const changed = [...new Set([...was.keys(), ...next.keys()])].filter(
          (id) => was.get(id) !== next.get(id),
        );
        if (!changed.length) continue;
        const sawIt = await settingsOf(ctx.db, project.id);
        await ctx.db
          .delete(ours.groupProject)
          .where(eq(ours.groupProject.projectId, project.id));
        if (next.size)
          await ctx.db.insert(ours.groupProject).values(
            [...next].map(([groupId, level]) => ({
              groupId,
              projectId: project.id,
              level,
            })),
          );
        if (!owner) await keepsAdmin(ctx, project.id);
        // One entry per project, so each one's history tells of it. The group
        // that was asked for comes first: the history shows that one.
        await record(
          ctx,
          "group.project",
          [group.id, ...changed.filter((id) => id !== group.id)].map((id) => {
            const state = (levels: typeof was) => ({
              group: names.get(id),
              project: project.name,
              level: stateIn(levels, id),
            });
            return {
              entity: "project",
              id: project.id,
              before: state(was),
              after: state(next),
            };
          }),
        );
        const seesIt = (await settingsOf(ctx.db, project.id)).filter(
          ({ level }) => level !== "none",
        );
        for (const { id, name, level } of sawIt)
          if (
            level !== "none" &&
            id !== group.id &&
            !seesIt.some((row) => row.id === id)
          )
            lostAccess.add(name);
      }
      return {
        group: group.name,
        project: target.slug,
        /** "parent": the project follows its parent now. */
        level,
        visibility: await whoSees(ctx.db, target.id),
        /** The other groups that had a level in one of these projects until now and have none any more. */
        lostAccess: [...lostAccess],
      };
    });
  },
});

/**
 * A project's own levels after one is set. In a subproject no level at all
 * means that it follows its parent, so a "none" that leaves nothing behind is
 * kept as Everyone's "none", and only "parent" takes that one away again.
 */
function ownLevels(
  was: Map<string, Level>,
  group: string,
  level: Level | "parent",
  subproject: boolean,
) {
  const next = new Map(was);
  if (level === "none" || level === "parent") next.delete(group);
  else next.set(group, level);
  if (!subproject) return next;
  if (level === "none" && (group === ours.everyoneId || !next.size))
    next.set(ours.everyoneId, "none");
  if (
    level === "parent" &&
    next.size === 1 &&
    next.get(ours.everyoneId) === "none"
  )
    next.clear();
  return next;
}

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

const sees = defineOp({
  name: "access.sees",
  mcp: "code-only",
  summary:
    "Workspace owner only. List what one person or agent sees: every project with its level and why.",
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
        .select({
          projectId: ours.groupProject.projectId,
          level: ours.groupProject.level,
          group: ours.group,
        })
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
        const given = rules.filter(
          (rule) =>
            rule.projectId === at.get(id) &&
            mine.has(rule.group.id) &&
            rule.level !== "none",
        );
        const most = Math.max(
          0,
          ...given.map(({ level }) => levelNames.indexOf(level)),
        );
        const has = on ? (level.get(id) ?? 0) : 2;
        return {
          ...project,
          parent: (parentId && byId.get(parentId)?.slug) || null,
          level: levelNames[has],
          /** Why its person may see it, or may not: open means as Everyone. */
          why: !on
            ? ("open" as const)
            : person?.kind === "human" && person.role === "owner"
              ? ("owner" as const)
              : has > most
                ? ("open" as const)
                : ("groups" as const),
          /** The groups of that person that have it. */
          groups: given.map(({ group }) => group.name),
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
