import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import { revertLatest, useUndo } from "../history/undo";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { shellQueries } from "../shell/data";
import type { Project, Side, Status, TaskCard, Tier } from "../tasks/model";
import { toast } from "../ui/Toast";

/** Every open task (drafts included); shared by the counts and the graph. */
export const openTasksQuery = opQuery("task.list", { limit: 500 });

export type OpenCount = { total: number; sales: number; produkt: number };

/** Open, non-draft tasks per project slug, split by side. */
export function useOpenCounts() {
  const { data } = useQuery(openTasksQuery);
  return useMemo(() => {
    const counts = new Map<string, OpenCount>();
    for (const task of data ?? []) {
      if (!task.project || task.status === "draft") continue;
      const count = counts.get(task.project) ?? {
        total: 0,
        sales: 0,
        produkt: 0,
      };
      count.total += 1;
      if (task.side) count[task.side] += 1;
      counts.set(task.project, count);
    }
    return counts;
  }, [data]);
}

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
 * UUID (timeline entries, comments and links in the history).
 */
export const taskIndexQuery = opQuery("task.list", {
  statuses: allStatuses,
  limit: 500,
});
export function useTaskIndex(enabled = true) {
  const { data } = useQuery({ ...taskIndexQuery, enabled });
  return useMemo(
    () =>
      new Map<string, Pick<TaskCard, "num" | "title">>(
        (data ?? []).map((task) => [task.id, task]),
      ),
    [data],
  );
}

/** A slug from a German name: "Kanzlei Müller & Söhne" → "kanzlei-mueller-soehne". */
export function slugify(name: string, taken: Set<string>) {
  const base =
    name
      .toLowerCase()
      .replace(/ä/g, "ae")
      .replace(/ö/g, "oe")
      .replace(/ü/g, "ue")
      .replace(/ß/g, "ss")
      .normalize("NFKD")
      .replace(/[̀-ͯ]/g, "")
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 60)
      .replace(/-+$/, "") || "projekt";
  let slug = base;
  for (let n = 2; taken.has(slug); n++) slug = `${base}-${n}`;
  return slug;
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
        const list = snapshot();
        const slug = slugify(values.name, new Set(list.map((p) => p.slug)));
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
        };
        return optimistic(
          (current) => [...current, temp],
          () =>
            op("project.create", {
              slug,
              name: values.name,
              tier: values.tier,
              parent: values.parent?.slug,
            }),
        );
      },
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
      archive: (project: Project) =>
        optimistic(
          (list) => list.filter((p) => p.id !== project.id),
          () => op("project.archive", { slug: project.slug }),
        ).then(
          () =>
            offerUndo(`${project.name} archiviert`, async () => {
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
