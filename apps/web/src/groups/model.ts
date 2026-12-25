import type { OpOutput } from "@zack/core";
import { opQuery } from "../lib/api";

export const groupsQuery = opQuery("group.list", {});

export type Overview = OpOutput<"group.list">;
export type Group = Overview["groups"][number];
/** Every level there is, as the menus list them, with its word on the screen. */
export const levels = ["edit", "view", "none"] as const;
export type Level = (typeof levels)[number];
export const levelKey = {
  none: "groups.levelNone",
  view: "groups.levelView",
  edit: "groups.levelEdit",
} as const satisfies Record<Level, string>;

/**
 * The sentences that explain the rules: what a group is, and who sees a
 * project without one. All of them are here, so a change of the rules finds
 * every sentence that has to follow.
 */
export const ruleText = {
  group: "groups.whatIs",
  noGroups: "groups.empty",
  firstGroup: "groups.emptyHint",
  perProject: "groups.perProject",
  projects: "groups.projectsHint",
  open: "groups.openRow",
} as const;

export type ProjectRow = Overview["projects"][number] & {
  /** 1 for a subproject. */
  depth: number;
  /** The project whose groups count here: itself, one above it, or none. */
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

/**
 * What a change does to the people who are not in the group: the open projects
 * it closes, subprojects included, and the subprojects that get groups of
 * their own and stop following. The server leaves a subproject to a chosen
 * project above it (`group.project`), so that one is not listed.
 */
export function sideEffects(
  overview: Overview,
  group: Group,
  chosen: ProjectRow[],
  level: Level,
) {
  const parents = new Map(
    overview.projects.map(({ slug, parent }) => [slug, parent]),
  );
  const picked = new Set(chosen.map(({ slug }) => slug));
  const ruled = (slug: string, except?: Group) =>
    overview.groups.some(
      (one) =>
        one !== except && one.projects.some((project) => project.slug === slug),
    );
  const follows = (slug: string) =>
    !ruled(slug) && picked.has(parents.get(slug) ?? "");
  return {
    closed:
      level === "none"
        ? []
        : projectRows(overview).filter(
            (row) => !row.rule && (picked.has(row.slug) || follows(row.slug)),
          ),
    split: chosen.filter(
      ({ slug, rule }) =>
        rule &&
        rule !== slug &&
        !follows(slug) &&
        (level !== "none" || ruled(rule, group)),
    ),
  };
}

/** Who the members list shows: a disabled person only to be taken out. */
export const candidates = (group: Group, { people }: Overview) =>
  people.filter(
    ({ handle, disabled }) => !disabled || group.members.includes(handle),
  );

/** The people a project is hidden from; a workspace owner sees everything. */
export function hiddenFrom(row: ProjectRow, { people, groups }: Overview) {
  if (!row.rule) return [];
  const inside = new Set(
    groups
      .filter((group) => levelOf(group, row) !== "none")
      .flatMap((group) => group.members),
  );
  return people.filter(
    ({ handle, owner, disabled }) => !owner && !disabled && !inside.has(handle),
  );
}

/** What a group can do, in numbers. */
export function countLevels(group: Group, rows: ProjectRow[]) {
  const levels = rows.map((row) => levelOf(group, row));
  return {
    edit: levels.filter((level) => level === "edit").length,
    view: levels.filter((level) => level === "view").length,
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
