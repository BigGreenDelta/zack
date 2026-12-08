import { useLocation } from "@tanstack/react-router";
import { useProjects } from "./data";
import { useShell } from "./shell-state";

/**
 * Opens the composer the way `C` does on this page: on a project page the
 * new task starts in that project, on the Pinnwand it goes on the Pinnwand.
 */
export function useNewTask() {
  const { openComposer } = useShell();
  const { bySlug } = useProjects();
  const path = useLocation({ select: (location) => location.pathname });
  return () => {
    const slug = path.match(/^\/projekte\/([^/]+)/)?.[1];
    const project = slug ? bySlug.get(decodeURIComponent(slug)) : undefined;
    openComposer(
      project
        ? { project: project.slug, side: project.focus }
        : path === "/pinnwand"
          ? { pinnwand: true }
          : undefined,
    );
  };
}

/**
 * Where the "Neue Aufgabe" control sits on a wide screen. Lists of tasks get
 * the wide pill, other task pages the orb alone; both float at the bottom
 * centre. Everywhere else the page is for reading, so the control waits in
 * the rail and nothing floats over the content.
 */
export function useNewTaskPlace(): "pill" | "orb" | "rail" {
  return useLocation({
    select: ({ pathname: path }) =>
      path === "/" ||
      path === "/backlog" ||
      path === "/pinnwand" ||
      path.startsWith("/projekte/")
        ? "pill"
        : path === "/alle" || path === "/inbox" || path === "/projekte"
          ? "orb"
          : "rail",
  });
}
