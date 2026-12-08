import { useState } from "react";
import { errorText } from "../lib/api";
import { useActors, useMe } from "../shell/data";
import type { Project } from "../tasks/model";
import { ActorName } from "../ui/Avatar";
import { cx } from "../ui/cx";
import { FieldMessage } from "../ui/Input";
import { useProjectActions } from "./data";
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
      <span className={cx("truncate text-meta text-text-3", className)}>
        Stand schreiben …
      </span>
    );
  const state = freshness(project.statusAt);
  const author = project.statusBy
    ? actors.byId.get(project.statusBy)
    : undefined;
  return (
    <span
      className={cx(
        "flex min-w-0 items-center gap-1.5 text-meta max-sm:line-clamp-2",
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
    </span>
  );
}

/**
 * The status line of a list row, written in place: click it, type, Enter
 * saves, Esc leaves it as it was, leaving the field saves too. No buttons,
 * nothing opens, the row does not move. A failed save keeps the text and
 * says what to do.
 */
export function StandInline({
  project,
  tabIndex,
}: {
  project: Project;
  tabIndex?: number;
}) {
  const actions = useProjectActions();
  const me = useMe();
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const save = (text: string) => {
    const value = text.trim();
    if (value === (project.statusText ?? "")) return setDraft(null);
    setError(null);
    actions.setStatus(project, value, me.id).then(
      () => setDraft(null),
      (failure) => setError(`${errorText(failure)} Versuche es noch einmal.`),
    );
  };

  if (draft === null)
    return (
      <button
        type="button"
        aria-label={`Stand von ${project.name} schreiben`}
        tabIndex={tabIndex}
        onClick={() => {
          setError(null);
          setDraft(project.statusText ?? "");
        }}
        className="press relative z-10 -mx-1.5 block max-w-[calc(100%+12px)] rounded-[8px] px-1.5 text-left outline-none hover-fine:bg-fill-2 focus-visible:outline-solid pointer-coarse:min-h-11 pointer-coarse:py-2"
      >
        <StandSnippet project={project} />
      </button>
    );
  return (
    <div className="relative z-10">
      <input
        // biome-ignore lint/a11y/noAutofocus: opened on purpose to type
        autoFocus
        value={draft}
        maxLength={600}
        aria-label={`Stand von ${project.name}`}
        aria-invalid={error ? true : undefined}
        placeholder="Was läuft gerade? Ein, zwei Sätze."
        onChange={(event) => {
          setDraft(event.target.value);
          setError(null);
        }}
        onFocus={(event) => event.currentTarget.select()}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            save(event.currentTarget.value);
          }
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            setError(null);
            setDraft(null);
          }
        }}
        onBlur={(event) => save(event.currentTarget.value)}
        className="well h-9 w-full rounded-[10px] px-2.5 text-meta text-text outline-none placeholder:text-text-3 focus:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_3px_rgb(111_157_255/0.22)] pointer-coarse:h-11 pointer-coarse:text-[16px]"
      />
      <FieldMessage>{error}</FieldMessage>
    </div>
  );
}
