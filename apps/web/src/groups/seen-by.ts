import { useQuery } from "@tanstack/react-query";
import { useT } from "../i18n";
import { opQuery } from "../lib/api";
import type { Project } from "../tasks/model";
import { useRights } from "./rights";

/**
 * Who sees a project now, for one sentence about it; nothing for whoever may
 * not know. It follows every change of the levels, also somebody else's.
 */
export function useSeenBy(project?: Project) {
  const t = useT();
  const { mayShare } = useRights();
  const able = !!project && mayShare(project);
  const { data } = useQuery({
    ...opQuery("access.explain", { project: project?.slug ?? "" }),
    enabled: able,
  });
  if (!able || !data) return undefined;
  const humans = data.people.filter(({ kind }) => kind === "human");
  return {
    /** Everyone and the groups that have it. */
    who: [
      ...(data.open ? [t("groups.everyone")] : []),
      ...data.groups
        .filter(({ level }) => level !== "none")
        .map(({ name }) => name),
    ],
    people: humans
      .filter(({ level }) => level !== "none")
      .map(({ name }) => name),
    /** Nobody else is in the workspace. */
    alone: humans.length === 1,
    /** A subproject without levels of its own. */
    follows: !!project.parentId && data.closedBy?.slug !== project.slug,
  };
}
