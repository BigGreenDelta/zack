import type { OpOutput } from "@zack/core";
import { opQuery } from "../lib/api";

export const groupsQuery = opQuery("group.list", {});

export type Overview = OpOutput<"group.list">;
export type Group = Overview["groups"][number];
export type Level = "none" | "view" | "edit" | "admin";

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

/** Who the members list shows: a disabled person only to be taken out. */
export const candidates = (group: Group, { people }: Overview) =>
  people.filter(
    ({ handle, disabled }) => !disabled || group.members.includes(handle),
  );
