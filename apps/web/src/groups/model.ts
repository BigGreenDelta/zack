import type { OpOutput } from "@zack/core";
import { opQuery } from "../lib/api";

export const groupsQuery = opQuery("group.list", {});

export type Overview = OpOutput<"group.list">;
export type Group = Overview["groups"][number];
/** Every level there is, as the menus list them, with its word on the screen. */
export const levels = ["admin", "edit", "view", "none"] as const;
export type Level = (typeof levels)[number];
export const levelKey = {
  none: "groups.levelNone",
  view: "groups.levelView",
  edit: "groups.levelEdit",
  admin: "groups.levelAdmin",
} as const satisfies Record<Level, string>;

/** What can be chosen: a level, or that a subproject follows its parent. */
export type Choice = Level | "parent";
/**
 * Everyone, the built-in group of all people, has Edit at most. An Admin who
 * is not the workspace owner cannot raise it from None (`mayOpen`).
 */
export const levelsFor = (
  { builtIn }: Pick<Group, "builtIn">,
  now: Level = "none",
  mayOpen = true,
) =>
  levels.filter(
    (level) =>
      !builtIn ||
      level === "none" ||
      (level !== "admin" && (mayOpen || now !== "none")),
  );

export const everyoneOf = ({ groups }: Overview) =>
  groups.find(({ builtIn }) => builtIn);

/**
 * The sentences that explain the rules: what a group is, and who sees a
 * project without a level. All of them are here, so a change of the rules
 * finds every sentence that has to follow.
 */
export const ruleText = {
  group: "groups.whatIs",
  everyone: "groups.whatIsEveryone",
  firstGroup: "groups.emptyHint",
  perProject: "groups.perProject",
  projects: "groups.projectsHint",
  open: "groups.openRow",
  alone: "groups.onlyYou",
} as const;

export type ProjectRow = Overview["projects"][number] & {
  /** 1 for a subproject. */
  depth: number;
  /** The project whose settings count here: itself, its parent, or none. */
  rule: string | null;
};

/** The projects as a tree, each with the project that decides who sees it. */
export function projectRows({ projects, groups }: Overview): ProjectRow[] {
  const bySlug = new Map(projects.map((project) => [project.slug, project]));
  const closed = new Set(
    groups.flatMap((group) => group.projects.map(({ slug }) => slug)),
  );
  const rule = (slug: string | null, left = 10): string | null =>
    !slug || !left
      ? null
      : closed.has(slug)
        ? slug
        : rule(bySlug.get(slug)?.parent ?? null, left - 1);
  const rows: ProjectRow[] = [];
  const add = (parent: string | null, depth: number) => {
    for (const project of projects) {
      const above =
        project.parent && bySlug.has(project.parent) ? project.parent : null;
      if (above !== parent) continue;
      // An archived project matters here only while a group has it.
      if (!project.archived || closed.has(project.slug))
        rows.push({ ...project, depth, rule: rule(project.slug) });
      add(project.slug, depth + 1);
    }
  };
  add(null, 0);
  return rows;
}

/** What a group may do in a project, by its own rule or the one above it. */
export function levelOf(group: Group, row: ProjectRow): Level {
  return group.projects.find(({ slug }) => slug === row.rule)?.level ?? "none";
}

/** A subproject without settings of its own has those of its parent. */
export const follows = (row: ProjectRow) =>
  !!row.parent && row.rule !== row.slug;

/** Everyone may see it. */
export const isOpen = (row: ProjectRow, overview: Overview) => {
  const everyone = everyoneOf(overview);
  return !!everyone && levelOf(everyone, row) !== "none";
};

/**
 * The settings as they would be after a change, worked out as the server does
 * (`group.project` with `keepOthers`): a subproject whose parent is changed
 * too goes on following it, and one that is set alone keeps what the other
 * groups had there.
 */
function changed(
  overview: Overview,
  group: Group,
  chosen: ProjectRow[],
  choice: Choice,
): Overview {
  const picked = new Set(chosen.map(({ slug }) => slug));
  const next = new Map(
    overview.groups.map((one) => [
      one.id,
      new Map(one.projects.map(({ slug, level }) => [slug, level])),
    ]),
  );
  for (const row of chosen) {
    if (follows(row) && picked.has(row.parent ?? "")) continue;
    for (const one of overview.groups) {
      const levels = next.get(one.id);
      const level = one.id === group.id ? choice : levelOf(one, row);
      levels?.delete(row.slug);
      if (choice === "parent" || level === "parent") continue;
      // "None" of a subproject is a setting too; Everyone's row keeps it.
      if (level !== "none" || (one.builtIn && row.parent))
        levels?.set(row.slug, level);
    }
  }
  return {
    ...overview,
    groups: overview.groups.map((one) => ({
      ...one,
      projects: [...(next.get(one.id) ?? [])].map(([slug, level]) => ({
        slug,
        level,
      })),
    })),
  };
}

const rank = (level: Level) => -levels.indexOf(level);

/**
 * What a change does beyond the group it is made for: which other groups lose
 * or get something, subprojects included, who sees a project no longer, and
 * which subprojects get settings of their own and stop following.
 */
export function sideEffects(
  overview: Overview,
  group: Group,
  chosen: ProjectRow[],
  choice: Choice,
) {
  const after = changed(overview, group, chosen, choice);
  const rows = new Map(projectRows(after).map((row) => [row.slug, row]));
  const picked = new Set(chosen.map(({ slug }) => slug));
  const moves = (gained: boolean) =>
    projectRows(overview).flatMap((row) => {
      const then = rows.get(row.slug);
      const groups = overview.groups.filter((one, index) => {
        if (one.id === group.id && choice !== "parent") return false;
        const now = after.groups[index];
        const step =
          (then && now ? rank(levelOf(now, then)) : rank("none")) -
          rank(levelOf(one, row));
        return gained ? step > 0 : step < 0;
      });
      return groups.length ? [{ row, groups }] : [];
    });
  const people = new Map<string, string>();
  for (const row of projectRows(overview)) {
    const then = rows.get(row.slug);
    const before = new Set(hiddenFrom(row, overview).map((one) => one.handle));
    if (then)
      for (const { handle, name } of hiddenFrom(then, after))
        if (!before.has(handle)) people.set(handle, name);
  }
  return {
    lost: moves(false),
    gained: moves(true),
    /** Who sees one of these projects no longer. */
    people: [...people.values()],
    split:
      choice === "parent"
        ? []
        : chosen.filter((row) => follows(row) && !picked.has(row.parent ?? "")),
  };
}

/**
 * Whether to ask first: the change concerns more than the group and level that
 * were just chosen. Showing a project to Everyone is asked by the server.
 */
export const asksFirst = (
  { lost, gained, people, split }: ReturnType<typeof sideEffects>,
  group: Group,
  choice: Choice,
) =>
  lost.length > 0 ||
  gained.length > 0 ||
  split.length > 0 ||
  (group.builtIn && choice === "none" && people.length > 0);

/** Who the members list shows: a disabled person only to be taken out. */
export const candidates = (group: Group, { people }: Overview) =>
  people.filter(
    ({ handle, disabled }) => !disabled || group.members.includes(handle),
  );

/** The people a project is hidden from; a workspace owner sees everything. */
export function hiddenFrom(row: ProjectRow, { people, groups }: Overview) {
  const inside = new Set(
    groups
      .filter((group) => levelOf(group, row) !== "none")
      .flatMap((group) => group.members),
  );
  return people.filter(
    ({ handle, owner, disabled }) => !owner && !disabled && !inside.has(handle),
  );
}

/**
 * One person has the workspace alone: that a project is hidden is no news
 * then, and no warning. One sentence says it for all of them.
 */
export const isAlone = ({ people }: Overview) =>
  people.filter(({ disabled }) => !disabled).length === 1;

/** What a group can do, in numbers. */
export function countLevels(group: Group, rows: ProjectRow[]) {
  const levels = rows.map((row) => levelOf(group, row));
  return {
    edit: levels.filter((level) => level === "edit").length,
    view: levels.filter((level) => level === "view").length,
    admin: levels.filter((level) => level === "admin").length,
  };
}

const plain = (text: string) =>
  text.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");

/** Whether every typed word is in one of the texts. */
export function matches(query: string, ...texts: string[]) {
  const text = plain(texts.join(" "));
  return plain(query)
    .split(/\s+/)
    .every((word) => text.includes(word));
}

/** Where the screen is: its view, and what is chosen there. */
export type GroupsPlace = {
  tab?: "projects" | "who";
  group?: string;
  project?: string;
  who?: string;
};

/** The same, read from an address. */
export function groupsPlace(search: Record<string, unknown>): GroupsPlace {
  const text = (value: unknown) =>
    typeof value === "string" && value ? value : undefined;
  return {
    tab:
      search.tab === "projects" || search.tab === "who"
        ? search.tab
        : undefined,
    group: text(search.group),
    project: text(search.project),
    who: text(search.who),
  };
}
