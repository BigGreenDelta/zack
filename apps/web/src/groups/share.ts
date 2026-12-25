import type { Project } from "../tasks/model";

export type Shared = Pick<Project, "slug" | "name" | "parentId">;

/** Shows who has a project; set by ShareProject.tsx, which the shell holds. */
let show: ((project: Shared) => void) | undefined;

export function shareWith(next: typeof show) {
  show = next;
  return () => {
    if (show === next) show = undefined;
  };
}

export const openShare = (project: Shared) => show?.(project);
