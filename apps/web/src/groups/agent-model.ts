import type { OpInput, OpOutput } from "@zack/core";
import { opQuery } from "../lib/api";

export const agentProjectsQuery = (agent?: string) =>
  opQuery("access.projects", agent ? { agent } : {});

export type AgentProjects = OpOutput<"access.projects">;
/** null: the same projects as its person. */
export type Choice = OpInput<"access.limit">["projects"];
type Level = NonNullable<Choice>[number]["level"];

export type ChoiceRow = AgentProjects["projects"][number] & {
  /** 0 for a project of its own, 1 for a subproject. */
  depth: number;
  /** What the agent may do here with this choice; null: it does not see it. */
  level: Level | null;
  /** The chosen project above that gives the level, if this one has none. */
  from: string | null;
};

/** The projects as a tree, each with what the choice means there. */
export function choiceRows(
  projects: AgentProjects["projects"],
  choice: NonNullable<Choice>,
): ChoiceRow[] {
  const bySlug = new Map(projects.map((project) => [project.slug, project]));
  const levels = new Map(choice.map(({ project, level }) => [project, level]));
  const nearest = (slug: string | null, left = 10): string | null =>
    !slug || !left
      ? null
      : levels.has(slug)
        ? slug
        : nearest(bySlug.get(slug)?.parent ?? null, left - 1);
  const rows: ChoiceRow[] = [];
  const add = (parent: string | null, depth: number) => {
    for (const project of projects) {
      const above =
        project.parent && bySlug.has(project.parent) ? project.parent : null;
      if (above !== parent) continue;
      const rule = nearest(project.slug);
      const level = rule ? (levels.get(rule) ?? null) : null;
      if (!project.archived || levels.has(project.slug))
        rows.push({
          ...project,
          depth,
          level: level && project.most === "view" ? "view" : level,
          from: rule === project.slug ? null : rule,
        });
      add(project.slug, depth + 1);
    }
  };
  add(null, 0);
  return rows;
}

/** The choice with one project set, or taken out (null). */
export const withProject = (
  choice: NonNullable<Choice>,
  project: string,
  level: Level | null,
): NonNullable<Choice> =>
  level === null
    ? choice.filter((item) => item.project !== project)
    : choice.some((item) => item.project === project)
      ? choice.map((item) =>
          item.project === project ? { project, level } : item,
        )
      : [...choice, { project, level }];
