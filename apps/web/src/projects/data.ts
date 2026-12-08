import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  freeSlug,
  sameProjectName,
  slugify as toSlug,
} from "@zack/core/project-identity";
import { useMemo } from "react";
import { revertLatest, useUndo } from "../history/undo";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { shellQueries } from "../shell/data";
import type { Project, Side, Status, TaskCard, Tier } from "../tasks/model";
import { toast } from "../ui/Toast";

/** Every open task (drafts included); used by the graph. */
export const openTasksQuery = opQuery("task.list", { limit: 500 });

const allStatuses: Status[] = [
  "draft",
  "backlog",
  "todo",
  "doing",
  "review",
  "done",
  "trash",
];

/**
 * Task numbers and titles by id, for records that point at a task by its
 * UUID (comments and links in the history).
 */
export const taskIndexQuery = opQuery("task.list", {
  statuses: allStatuses,
  limit: 500,
});
export function useTaskIndex() {
  const { data } = useQuery(taskIndexQuery);
  return useMemo(
    () =>
      new Map<string, Pick<TaskCard, "num" | "title">>(
        (data ?? []).map((task) => [task.id, task]),
      ),
    [data],
  );
}

/** A free slug for `name`; see `@zack/core/project-identity`. */
export function slugify(name: string, taken: Set<string>) {
  return freeSlug(toSlug(name), taken);
}

/** Every project, archived ones included: the archive and the create checks. */
export const allProjectsQuery = opQuery("project.list", { archived: true });

/**
 * The project a new name would collide with: same slug and the same name
 * (case and spacing aside). Creating it again would fail; the create line
 * offers to restore or open it instead.
 */
export function existingProject(name: string, all: Project[]) {
  const slug = toSlug(name);
  return all.find((p) => p.slug === slug && sameProjectName(p.name, name));
}

const projectsKey = shellQueries.projects.queryKey;

/** Project writes with optimistic cache updates, rollback and undo. */
export function useProjectActions() {
  const client = useQueryClient();
  const offerUndo = useUndo();

  return useMemo(() => {
    const snapshot = () => client.getQueryData<Project[]>(projectsKey) ?? [];
    const settle = () => {
      void client.invalidateQueries({ queryKey: projectsKey });
      void client.invalidateQueries({ queryKey: opKey("history.list") });
    };
    /** Applies `change` to the cached list, runs `write`, rolls back on error. */
    async function optimistic<T>(
      change: (list: Project[]) => Project[],
      write: () => Promise<T>,
    ) {
      await client.cancelQueries({ queryKey: projectsKey });
      const before = snapshot();
      client.setQueryData<Project[]>(projectsKey, change(before));
      try {
        return await write();
      } catch (error) {
        client.setQueryData(projectsKey, before);
        throw error;
      } finally {
        settle();
      }
    }
    const patch =
      (slug: string, values: Partial<Project>) => (list: Project[]) =>
        list.map((p) => (p.slug === slug ? { ...p, ...values } : p));

    return {
      create: (values: { name: string; tier: Tier; parent?: Project }) => {
        const all =
          client.getQueryData<Project[]>(allProjectsQuery.queryKey) ??
          snapshot();
        // Only for the optimistic row; the server derives the real slug.
        const slug = slugify(values.name, new Set(all.map((p) => p.slug)));
        const now = new Date().toISOString();
        const temp: Project = {
          id: `temp-${slug}`,
          createdAt: now,
          slug,
          name: values.name,
          tier: values.tier,
          parentId: values.parent?.id ?? null,
          focus: null,
          statusText: null,
          statusAt: null,
          statusBy: null,
          color: null,
          sort: 0,
          archivedAt: null,
          clientId: null,
          client: null,
          billable: false,
          note: null,
          externalRef: null,
          budgetMinutes: null,
          open: { total: 0, sales: 0, produkt: 0 },
        };
        return optimistic(
          (current) => [...current, temp],
          () =>
            op("project.create", {
              name: values.name,
              tier: values.tier,
              parent: values.parent?.slug,
            }),
        );
      },
      /** Rejects with the server error so the dialog can show it inline. */
      update: (
        project: Project,
        values: Partial<Pick<Project, "name" | "tier" | "color" | "focus">>,
      ) =>
        optimistic(patch(project.slug, values), () =>
          op("project.update", { slug: project.slug, ...values }),
        ),
      setFocus: (project: Project, focus: Side | null) =>
        optimistic(patch(project.slug, { focus }), () =>
          op("project.update", { slug: project.slug, focus }),
        ).catch((error) => toast.error(errorText(error))),
      /** Rejects with the server error so the editor can show it inline. */
      setStatus: (project: Project, text: string, actorId: string) =>
        optimistic(
          patch(project.slug, {
            statusText: text,
            statusAt: new Date().toISOString(),
            statusBy: actorId,
          }),
          () => op("project.status", { slug: project.slug, text }),
        ),
      /**
       * Brings an archived project back, into `tier` when it was asked for
       * from another area's create line.
       */
      restore: (project: Project, tier: Tier = project.tier) =>
        optimistic(
          (list) => [
            ...list.filter((p) => p.id !== project.id),
            { ...project, tier, archivedAt: null },
          ],
          async () => {
            await op("project.restore", { slug: project.slug });
            if (tier !== project.tier)
              await op("project.update", { slug: project.slug, tier });
          },
        ).then(
          () =>
            offerUndo(`${project.name} wiederhergestellt`, async () => {
              if (tier !== project.tier)
                await revertLatest(
                  { entity: "project", entityId: project.id },
                  "project.update",
                );
              await revertLatest(
                { entity: "project", entityId: project.id },
                "project.restore",
              );
              settle();
            }),
          (error) => {
            toast.error(errorText(error));
            throw error;
          },
        ),
      archive: (project: Project) =>
        optimistic(
          (list) => list.filter((p) => p.id !== project.id),
          () => op("project.archive", { slug: project.slug }),
        ).then(
          () =>
            offerUndo(`${project.name} liegt jetzt im Archiv`, async () => {
              await revertLatest(
                { entity: "project", entityId: project.id },
                "project.archive",
              );
              settle();
            }),
          (error) => toast.error(errorText(error)),
        ),
    };
  }, [client, offerUndo]);
}
