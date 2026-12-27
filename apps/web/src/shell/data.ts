import { useQuery, useSuspenseQuery } from "@tanstack/react-query";
import { isAiAuthor } from "@zack/core/agent-name";
import { waitingCount } from "@zack/core/inbox-cards";
import { resolveLanguage } from "@zack/i18n";
import { useMemo } from "react";
import { aliasesQuery } from "../agents/handles";
import { opQuery } from "../lib/api";
import type { Actor, Project, Tier } from "../tasks/model";
import { projectHues } from "../ui/hue";

/** Queries every page of the shell needs; prefetched by the `_app` loader. */
export const shellQueries = {
  me: opQuery("me", {}),
  actors: opQuery("actor.list", {}),
  projects: opQuery("project.list", {}),
  inbox: opQuery("inbox.list", { includeAllKinds: true, bundles: true }),
};

/**
 * The Inbox while it is on screen: a snoozed card's time can pass while the
 * page sits idle, and the server only lists it again once asked. A bounded
 * half-minute poll brings it back; it stops when the page is left.
 */
export const inboxWhileOpen = {
  ...shellQueries.inbox,
  refetchInterval: 30_000,
  refetchIntervalInBackground: false,
};

export function useMe() {
  return useSuspenseQuery(shellQueries.me).data;
}

/** Whether the server can read notes with AI; without a key an agent does. */
export const useAi = () => useMe().ai === true;

export function useWorkspaceLanguage() {
  return resolveLanguage({ workspace: useMe().workspaceLanguage });
}

export function useActors() {
  const { data } = useQuery(shellQueries.actors);
  const { data: aliases } = useQuery(aliasesQuery);
  return useMemo(() => {
    // Resolve signatures and old links, but offer only teammates at desks and in pickers.
    const all = data ?? [];
    const list = all.filter((a) => !isAiAuthor(a));
    const byHandle = new Map<string, Actor>(all.map((a) => [a.handle, a]));
    const byId = new Map<string, Actor>(all.map((a) => [a.id, a]));
    for (const { agentId, handle } of aliases ?? []) {
      const agent = byId.get(agentId);
      if (agent && !byHandle.has(handle)) byHandle.set(handle, agent);
    }
    return {
      list,
      aliases,
      byHandle,
      byId,
      humans: list.filter((a) => a.kind === "human"),
      agents: list.filter((a) => a.kind === "agent"),
    };
  }, [data, aliases]);
}

export type ProjectNode = Project & { children: Project[] };

/**
 * The projects shown at the top level: those without a parent, and those
 * whose parent is not in `list` (archived). The rail and the Projekte page
 * share this rule.
 */
export function rootProjects<P extends Pick<Project, "id" | "parentId">>(
  list: P[],
) {
  const ids = new Set(list.map((p) => p.id));
  return list.filter((p) => !p.parentId || !ids.has(p.parentId));
}

export function useProjects() {
  const { data } = useQuery(shellQueries.projects);
  return useMemo(() => {
    const list = data ?? [];
    const bySlug = new Map<string, Project>(list.map((p) => [p.slug, p]));
    const byId = new Map<string, Project>(list.map((p) => [p.id, p]));
    const tree = (tier: Tier): ProjectNode[] =>
      rootProjects(list)
        .filter((p) => p.tier === tier)
        .map((p) => ({
          ...p,
          children: list.filter((child) => child.parentId === p.id),
        }));
    const hues = projectHues(list);
    /** The bead hue of a project; a subproject wears a shade of its parent's. */
    const hue = (slug: string) => {
      const project = bySlug.get(slug);
      return project ? hues.get(project.id) : undefined;
    };
    return { list, bySlug, byId, tree, hue };
  }, [data]);
}

/** Cards waiting in the Inbox: what the stack counts, not raw rows. */
export function useInboxCount() {
  const { data } = useQuery(shellQueries.inbox);
  return waitingCount(data ?? []);
}
