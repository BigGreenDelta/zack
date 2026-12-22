import { useLanguage, useT } from "../i18n";
import { errorText } from "../lib/api";
import { useInlineDraft } from "../lib/draft";
import { inputLimit } from "../lib/limits";
import { useActors, useMe } from "../shell/data";
import type { Project } from "../tasks/model";
import { ActorName, Avatar } from "../ui/Avatar";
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
 * The project status with its age, two lines at most (three on a phone project page). The age stands
 * `beside` the text with its author (the project page) or flows `inline`
 * right after the last word (a list row). Stale text dims and says
 * "outdated"/"veraltet".
 */
export function StandText({
  project,
  age,
}: {
  project: Project;
  age: "beside" | "inline";
}) {
  const t = useT();
  const language = useLanguage();
  const actors = useActors();
  const me = useMe();
  if (!project.statusText || !project.statusAt) return null;
  const state = freshness(project.statusAt);
  const author = project.statusBy
    ? actors.byId.get(project.statusBy)
    : undefined;
  const when = (
    <time dateTime={project.statusAt} suppressHydrationWarning>
      {ago(project.statusAt, undefined, language)}
      {state === "stale" && t("webProjects.staleSuffix")}
    </time>
  );
  if (age === "inline")
    return (
      <span
        className={cx(
          "line-clamp-2 text-meta [overflow-wrap:anywhere]",
          fade[state],
        )}
      >
        {project.statusText}
        <span className="text-text-3">
          {" · "}
          {author?.kind === "agent" && (
            <>
              <ActorName actor={author} />{" "}
            </>
          )}
          {when}
        </span>
      </span>
    );
  return (
    <span className="flex min-w-0 flex-1 items-start gap-3 max-sm:flex-col max-sm:gap-1">
      <span
        className={cx(
          "line-clamp-2 min-w-0 flex-1 text-body whitespace-pre-line max-sm:line-clamp-3 max-sm:flex-none",
          state === "fresh" ? "text-text" : fade[state],
        )}
      >
        {project.statusText}
      </span>
      <span className="mt-0.5 flex shrink-0 items-center gap-1.5 text-meta text-text-3">
        {author && <Avatar actor={author} size="xs" me={author.id === me.id} />}
        {when}
      </span>
    </span>
  );
}

/** The text being written for a project's status, and how it is saved. */
export function useStandDraft(project: Project) {
  const t = useT();
  const language = useLanguage();
  const actions = useProjectActions();
  const me = useMe();
  return useInlineDraft({
    save: (text) => actions.setStatus(project, text, me.id),
    describe: (failure) =>
      t("webProjects.retryError", { error: errorText(failure, language) }),
  });
}
export type StandDraft = ReturnType<typeof useStandDraft>;

/**
 * The status line of a list row, written in place: click it, type, Enter
 * saves, Shift+Enter starts a new line, Esc leaves it as it was, leaving the
 * field saves too. No buttons, nothing opens. A project without a status
 * shows nothing here; the row offers to write one (`WriteStand`, its menu).
 * The text stays in the field until the save is done, so what is typed while
 * it runs is never lost; a failed save keeps the text and says what to do.
 */
export function StandInline({
  project,
  stand,
  tabIndex,
}: {
  project: Project;
  stand: StandDraft;
  tabIndex?: number;
}) {
  const t = useT();
  const me = useMe();
  if (stand.draft === null)
    return project.statusText ? (
      <button
        type="button"
        data-own-enter
        aria-label={t("webProjects.writeStatusFor", { name: project.name })}
        tabIndex={tabIndex}
        onClick={() => stand.open(project.statusText ?? "")}
        className="press relative z-10 -mx-1.5 mt-0.5 block max-w-[calc(100%+12px)] rounded-[8px] px-1.5 text-left outline-none hover-fine:bg-fill-2 focus-visible:outline-solid pointer-coarse:min-h-11"
      >
        <StandText project={project} age="inline" />
      </button>
    ) : null;
  return (
    <div className="relative z-10 mt-1.5">
      <textarea
        // biome-ignore lint/a11y/noAutofocus: opened on purpose to type
        autoFocus
        value={stand.draft}
        rows={Math.min(4, stand.draft.split("\n").length)}
        maxLength={inputLimit("status", me.kind)}
        aria-label={t("webProjects.statusFor", { name: project.name })}
        aria-invalid={stand.error ? true : undefined}
        aria-busy={stand.saving || undefined}
        placeholder={t("webProjects.statusPlaceholderShort")}
        onChange={(event) => stand.change(event.target.value)}
        onFocus={(event) => event.currentTarget.select()}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.shiftKey) {
            event.preventDefault();
            stand.submit();
          }
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            stand.cancel();
          }
        }}
        onBlur={stand.submit}
        className="well min-h-9 w-full resize-none rounded-[10px] px-2.5 py-1.5 text-meta text-text outline-none placeholder:text-text-3 focus:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_3px_rgb(from_var(--color-strom)_r_g_b/0.22)] pointer-coarse:min-h-11 pointer-coarse:text-[16px]"
      />
      <FieldMessage>{stand.error}</FieldMessage>
    </div>
  );
}

/** On a row without a status: the offer to write one, beside the name while the row has the pointer or the focus. */
export function WriteStand({
  project,
  stand,
  tabIndex,
}: {
  project: Project;
  stand: StandDraft;
  tabIndex?: number;
}) {
  const t = useT();
  if (project.statusText || stand.draft !== null) return null;
  return (
    <button
      type="button"
      data-own-enter
      aria-label={t("webProjects.writeStatusFor", { name: project.name })}
      tabIndex={tabIndex}
      onClick={() => stand.open("")}
      className="press relative z-10 shrink-0 rounded-[8px] px-1.5 text-meta text-text-2 opacity-0 outline-none transition-opacity duration-150 group-hover:opacity-100 hover-fine:text-text focus-visible:opacity-100 focus-visible:outline-solid pointer-coarse:hidden"
    >
      {t("webProjects.writeStatusEllipsis")}
    </button>
  );
}
