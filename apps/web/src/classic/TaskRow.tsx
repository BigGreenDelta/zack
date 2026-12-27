import { FieldMeta, hasFieldValues } from "../fields/FieldMeta";
import { TaskRunStatus } from "../tasks/AgentRuns";
import { decisionLabel, sideKey } from "../tasks/labels";
import { dueWord, expiryPhrase, showsSides } from "../tasks/model";
import {
  RowFrame,
  RowMenu,
  RowTitle,
  TaskCheck,
  type TaskRowProps,
  useRow,
} from "../tasks/row";
import { ActorName, Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";

/**
 * Classic's row: a headline and a ring. On desktop, metadata sits calmly on
 * the second line and date/assignee/menu on the right; on a phone, person,
 * dates and backlog expiry move under the title so the title keeps full width
 * and every tap target is at least 44 px.
 */
export function ClassicRow(props: TaskRowProps) {
  const row = useRow(props);
  const {
    task,
    t,
    language,
    draft,
    blocker,
    working,
    draftOf,
    project,
    due,
    planned,
    overdue,
    dueIsToday,
    expiring,
  } = row;
  const { assignee, actions, holds = 0, onExtend } = props;
  const showDesktopSecond =
    project ||
    draftOf ||
    task.decision ||
    blocker ||
    working ||
    planned ||
    hasFieldValues(task) ||
    holds > 0 ||
    (row.time && (props.timingActors?.length ?? 0) > 0);
  const showMobileSecond =
    showDesktopSecond ||
    !props.hideAssignee ||
    draft ||
    task.status === "review" ||
    due !== null;
  return (
    <RowFrame
      row={row}
      menu={!!actions}
      onHover={props.onHover}
      className="min-h-[calc(var(--row)+10px)] grid-cols-[22px_minmax(0,1fr)_auto] gap-x-3.5 rounded-card py-1.5 pr-3 pl-4 max-sm:min-h-[calc(var(--row-narrow)+10px)] max-sm:grid-cols-[28px_minmax(0,1fr)_auto] max-sm:items-start max-sm:gap-x-3 max-sm:rounded-[18px] max-sm:py-2.5 max-sm:pr-1.5 max-sm:pl-3.5"
    >
      {row.urgent && (
        <span
          role="img"
          aria-label={t("webViews.highPriority")}
          className="edge-glut absolute top-1/2 left-0 h-[26px] w-[3px] -translate-y-1/2 rounded-full max-sm:top-4 max-sm:h-[30px] max-sm:translate-y-0"
        />
      )}
      {/* Blocked: a Bernstein edge; the reason is the one line under the title. */}
      {blocker && (
        <span
          aria-hidden="true"
          className="edge-bernstein absolute top-1/2 left-0 h-[26px] w-[3px] -translate-y-1/2 rounded-full max-sm:top-4 max-sm:h-[30px] max-sm:translate-y-0"
        />
      )}
      <div className="max-sm:pt-0.5">
        <TaskCheck
          status={task.status}
          state={row.ring}
          done={row.done}
          label={draft ? t("webTasks.openDraft") : t("webTasks.markDone")}
          onClick={row.check}
        />
      </div>

      <div className="min-w-0">
        <RowTitle
          row={row}
          className="text-title line-clamp-2 text-pretty after:rounded-card max-sm:line-clamp-3 max-sm:text-[17px] max-sm:leading-[22px] max-sm:after:rounded-[18px]"
        />
        {showMobileSecond ? (
          <div
            className={cx(
              "mt-[3px] flex min-w-0 items-center gap-x-[8px] text-[13px] leading-[17px] text-text-2 max-sm:mt-1.5 max-sm:flex-wrap max-sm:gap-y-1 max-sm:text-[13.5px] max-sm:leading-[18px]",
              !showDesktopSecond && "sm:hidden",
            )}
          >
            {project && (
              <span className="flex min-w-0 shrink items-center gap-[7px]">
                <Bead hue={props.hue} />
                <span className="truncate">{project.name}</span>
              </span>
            )}
            {showsSides(project) && task.side && (
              <span className="shrink-0 text-[11.5px] font-semibold text-text-2">
                {t(sideKey[task.side])}
              </span>
            )}
            <FieldMeta task={task} />
            {/* Phone only: person moves under the title so the title keeps full width; a working agent is already named by its live line. */}
            {!props.hideAssignee && !working && (
              <span className="hidden shrink-0 items-center gap-1.5 max-sm:inline-flex">
                {assignee ? (
                  <>
                    <Avatar
                      actor={assignee}
                      size="xs"
                      me={assignee.handle === props.meHandle}
                    />
                    <span
                      className={cx(
                        "max-w-32 truncate text-text-2",
                        assignee.kind === "agent" && "font-mono text-[12px]",
                      )}
                    >
                      {assignee.kind === "agent"
                        ? assignee.handle
                        : assignee.name.split(" ")[0]}
                    </span>
                  </>
                ) : (
                  <span className="text-text-3">{t("nav.pinboard")}</span>
                )}
              </span>
            )}
            {draft && (
              <span className="hidden max-sm:inline-flex">
                <Chip tone="draft">{t("labels.statusDraft")}</Chip>
              </span>
            )}
            {task.status === "review" && (
              <span className="hidden max-sm:inline-flex">
                <Chip tone="gold">{t("webTasks.statusReviewShort")}</Chip>
              </span>
            )}
            {planned && (
              <span className="shrink-0 text-text-2">
                {t("webViews.planned", { date: planned })}
              </span>
            )}
            {due && (
              <span
                className={cx(
                  "tabular hidden shrink-0 whitespace-nowrap max-sm:inline",
                  overdue
                    ? "font-medium text-glut"
                    : dueIsToday
                      ? "font-semibold text-text"
                      : "text-text-2",
                )}
              >
                {dueIsToday
                  ? t("webTasks.dueToday")
                  : t("webTasks.dueOnShort", {
                      date: dueWord(task.dueOn ?? "", undefined, language),
                    })}
              </span>
            )}
            {row.time &&
              props.timingActors?.map((actor) => (
                <span
                  key={actor.id}
                  title={t("webTasks.timerRunningBy", { name: actor.name })}
                  className="inline-flex shrink-0 items-center gap-1 text-strom"
                >
                  <span className="size-1.5 rounded-full bg-strom" />
                  <Avatar actor={actor} size="xs" />
                </span>
              ))}
            {holds > 0 && (
              <span className="shrink-0 font-medium text-glut-ink">
                {t("desks.holdsUp", { count: holds })}
              </span>
            )}
            {task.decision && (
              <span className="min-w-0 truncate text-bernstein max-sm:whitespace-normal">
                {decisionLabel(t, task.decision)}
              </span>
            )}
            {blocker && (
              <span
                title={blocker}
                className="min-w-0 truncate text-bernstein max-sm:line-clamp-2 max-sm:whitespace-normal max-sm:[overflow-wrap:anywhere]"
              >
                <span className="sr-only">{t("webViews.blockedPrefix")}</span>
                {blocker}
              </span>
            )}
            {working && !blocker && !task.decision && (
              <span className="flex min-w-0 items-center gap-[7px] text-strom-ink">
                <span className="min-w-0 truncate font-mono text-[0.9em]">
                  {working.handle}
                </span>
                <span className="shrink-0">{t("webTasks.agentWorking")}</span>
                <span className="livebar shrink-0" aria-hidden="true" />
              </span>
            )}
            {draftOf && !working && !blocker && (
              <ActorName actor={draftOf} className="shrink-0" />
            )}
          </div>
        ) : null}

        {/* Phone only: explicit backlog expiry and 1-tap keep right under the title. */}
        {expiring !== null && !row.leaving && (
          <div className="relative z-10 mt-2 hidden flex-wrap items-center gap-2 max-sm:flex @max-[520px]:flex">
            <span
              className={cx(
                "text-[13.5px]",
                expiring <= 1 ? "font-medium text-glut" : "text-text-2",
              )}
            >
              {expiryPhrase(expiring, language)}
            </span>
            {onExtend && (
              <Button
                size="sm"
                variant="secondary"
                className="max-sm:h-11 max-sm:px-3.5"
                onClick={(event) => {
                  event.stopPropagation();
                  onExtend(task);
                }}
              >
                {t("webTasks.keepSevenDays")}
              </Button>
            )}
          </div>
        )}

        {task.status === "doing" && <TaskRunStatus task={task.num} />}
      </div>

      {/* Right rail: desktop shows metadata + keep + assignee + menu; phone keeps only the 44px menu. */}
      <div className="flex shrink-0 items-center gap-2.5 text-meta text-text-2 max-sm:-mt-1">
        {draft && (
          <Chip tone="draft" className="max-sm:hidden">
            {t("labels.statusDraft")}
          </Chip>
        )}
        {task.status === "review" && (
          <Chip tone="gold" className="max-sm:hidden">
            {t("webTasks.statusReviewShort")}
          </Chip>
        )}
        {due && (
          <span
            title={
              task.dueOn
                ? t("webTasks.dueOnDate", { date: task.dueOn })
                : undefined
            }
            className={cx(
              "tabular whitespace-nowrap max-sm:hidden",
              overdue
                ? "font-medium text-glut"
                : dueIsToday && "font-semibold text-text",
            )}
          >
            {planned && !dueIsToday
              ? t("webTasks.dueOnShort", {
                  date: dueWord(task.dueOn ?? "", undefined, language),
                })
              : due}
          </span>
        )}
        {expiring !== null && (
          <span className="flex items-center gap-2 max-sm:hidden @max-[520px]:hidden">
            <span
              className={cx(
                "tabular whitespace-nowrap",
                expiring <= 1 ? "font-medium text-glut" : "text-text-2",
              )}
            >
              {expiryPhrase(expiring, language)}
            </span>
            {onExtend && !row.leaving && (
              <Button
                size="sm"
                variant="secondary"
                className="relative z-10 h-7 px-2.5 text-[12.5px]"
                onClick={(event) => {
                  event.stopPropagation();
                  onExtend(task);
                }}
              >
                {t("webTasks.keepSevenDays")}
              </Button>
            )}
          </span>
        )}
        {!props.hideAssignee && (
          <span className="max-sm:hidden">
            {assignee ? (
              <Avatar
                actor={assignee}
                size="xs"
                me={assignee.handle === props.meHandle}
              />
            ) : (
              <span
                className="block size-5 rounded-full border border-dashed border-contrast/30"
                title={t("webViews.unassigned")}
              />
            )}
          </span>
        )}
        {actions && (
          <RowMenu
            row={row}
            className="relative -my-1 duration-150 max-sm:my-0 max-sm:opacity-100"
          >
            {actions}
          </RowMenu>
        )}
      </div>
    </RowFrame>
  );
}
