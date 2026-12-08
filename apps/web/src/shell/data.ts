import { useQuery, useSuspenseQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { opQuery } from "../lib/api";
import type { Actor, Project, Tier } from "../tasks/model";
import { projectHue } from "../ui/hue";

/** Queries every page of the shell needs; prefetched by the `_app` loader. */
export const shellQueries = {
  me: opQuery("me", {}),
  actors: opQuery("actor.list", {}),
  projects: opQuery("project.list", {}),
  inbox: opQuery("inbox.list", {}),
};

export function useMe() {
  return useSuspenseQuery(shellQueries.me).data;
}

export function useActors() {
  const { data } = useQuery(shellQueries.actors);
  return useMemo(() => {
    const list = data ?? [];
    const byHandle = new Map<string, Actor>(list.map((a) => [a.handle, a]));
    const byId = new Map<string, Actor>(list.map((a) => [a.id, a]));
    return {
      list,
      byHandle,
      byId,
      humans: list.filter((a) => a.kind === "human"),
      agents: list.filter((a) => a.kind === "agent"),
    };
  }, [data]);
}

export type ProjectNode = Project & { children: Project[] };

export function useProjects() {
  const { data } = useQuery(shellQueries.projects);
  return useMemo(() => {
    const list = data ?? [];
    const bySlug = new Map<string, Project>(list.map((p) => [p.slug, p]));
    const byId = new Map<string, Project>(list.map((p) => [p.id, p]));
    const tree = (tier: Tier): ProjectNode[] =>
      list
        .filter((p) => p.tier === tier && !p.parentId)
        .map((p) => ({
          ...p,
          children: list.filter((child) => child.parentId === p.id),
        }));
    /** The bead hue of a project; a subproject wears its parent's. */
    const hue = (slug: string) => {
      const project = bySlug.get(slug);
      if (!project) return undefined;
      const parent = project.parentId ? byId.get(project.parentId) : null;
      return projectHue(project, parent);
    };
    return { list, bySlug, byId, tree, hue };
  }, [data]);
}

export function useInboxCount() {
  const { data } = useQuery(shellQueries.inbox);
  return data?.length ?? 0;
}
