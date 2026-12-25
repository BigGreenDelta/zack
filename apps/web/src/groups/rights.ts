import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { useT } from "../i18n";
import { archivedProjectsQuery } from "../projects/data";
import { useMe, useProjects } from "../shell/data";
import type { Project } from "../tasks/model";
import { toast } from "../ui/Toast";
import { levels } from "./model";

type Leveled = Pick<Project, "level">;

const reaches = (project: Leveled, level: "edit" | "admin") =>
  levels.indexOf(project.level) <= levels.indexOf(level);

/**
 * What the person may do, so that no button is shown that the server would
 * refuse (packages/core/src/acl/needs.ts says which operation needs what).
 * Something without a project belongs to everyone, and of a project that is
 * not in the list, an archived one, the server knows better.
 */
export function useRights() {
  const me = useMe();
  const { bySlug, byId } = useProjects();
  return useMemo(() => {
    const owner = me.kind === "human" && me.role === "owner";
    const of = (project: string | null | undefined) =>
      project ? (bySlug.get(project) ?? byId.get(project)) : undefined;
    return {
      owner,
      /** Tasks, pages and everything else in a project, by its slug or id. */
      mayEdit: (project: string | null | undefined) => {
        const found = of(project);
        return !found || reaches(found, "edit");
      },
      /** The project itself: name, settings, fields, place, archive. */
      mayAdmin: (project: Leveled) => reaches(project, "admin"),
      /** Who has the project; never while it is only being made. */
      mayShare: (project: Leveled & { id: string }) =>
        me.kind === "human" &&
        !project.id.startsWith("temp-") &&
        reaches(project, "admin"),
    };
  }, [me, bySlug, byId]);
}

/**
 * `mayEdit` for one open page, also in an archived project: its level is
 * looked up, and until it is known the page is only to be read.
 */
export function useMayEditIn(project: string | null) {
  const { mayEdit } = useRights();
  const { bySlug } = useProjects();
  const listed = !project || bySlug.has(project);
  const { data, isFetching } = useQuery({
    ...archivedProjectsQuery,
    enabled: !listed,
  });
  if (listed) return mayEdit(project);
  const found = data?.find(({ slug }) => slug === project);
  // An old list may not have the project yet: wait for the new one.
  return found ? reaches(found, "edit") : !isFetching;
}

/**
 * For keys, which have no button that could be missing: true, and said so,
 * when the task may only be read.
 */
export function useViewOnly() {
  const { mayEdit } = useRights();
  const t = useT();
  return (task: { project: string | null }) => {
    if (mayEdit(task.project)) return false;
    toast(t("groups.viewOnly"));
    return true;
  };
}
