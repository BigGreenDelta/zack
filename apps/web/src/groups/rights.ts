import { useMemo } from "react";
import { useMe, useProjects } from "../shell/data";
import type { Project } from "../tasks/model";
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
