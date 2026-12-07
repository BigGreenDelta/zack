import { useActors } from "../shell/data";
import type { Project } from "../tasks/model";
import { ActorName } from "../ui/Avatar";
import { cx } from "../ui/cx";
import { ago, type Freshness, freshness } from "./time";

/** Text color per freshness: old information fades. */
export const fade: Record<Freshness, string> = {
  fresh: "text-text-2",
  aging: "text-text-2/75",
  stale: "text-text-3",
};

/**
 * The project status in one line, for lists: the text, who set it and how
 * old it is. Stale text dims and says "veraltet".
 */
export function StandSnippet({
  project,
  className,
}: {
  project: Project;
  className?: string;
}) {
  const actors = useActors();
  if (!project.statusText || !project.statusAt)
    return (
      <p className={cx("truncate text-meta text-text-3", className)}>
        Noch kein Stand
      </p>
    );
  const state = freshness(project.statusAt);
  const author = project.statusBy
    ? actors.byId.get(project.statusBy)
    : undefined;
  return (
    <p
      className={cx(
        "flex min-w-0 items-center gap-1.5 text-meta max-sm:line-clamp-2 max-sm:block",
        fade[state],
        className,
      )}
    >
      <span className="min-w-0 truncate max-sm:whitespace-normal">
        {project.statusText}
      </span>
      <span aria-hidden="true" className="shrink-0 text-text-3 max-sm:px-1">
        ·
      </span>
      {author?.kind === "agent" && (
        <ActorName
          actor={author}
          className="shrink-0 text-text-3 max-sm:mr-1"
        />
      )}
      <time
        dateTime={project.statusAt}
        suppressHydrationWarning
        className={cx(
          "shrink-0 whitespace-nowrap",
          state === "fresh" ? "text-text-3" : "text-text-2",
        )}
      >
        {ago(project.statusAt)}
        {state === "stale" && " · veraltet"}
      </time>
    </p>
  );
}
