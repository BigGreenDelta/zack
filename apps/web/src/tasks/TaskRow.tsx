import { memo } from "react";
import { ClassicRow } from "../classic/TaskRow";
import { FieldMeta } from "../fields/FieldMeta";
import { useClassic } from "../settings/view";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { TaskRunStatus } from "./AgentRuns";
import { decisionLabel } from "./labels";
import { dueWord, expiryPhrase } from "./model";
import {
  RowFrame,
  RowMenu,
  RowTitle,
  TaskCheck,
  type TaskRowProps,
  useRow,
} from "./row";

/** One task in a list: one line in the new design, two in Classic. */
export const TaskRow = memo(function TaskRow(props: TaskRowProps) {
  return useClassic() ? <ClassicRow {...props} /> : <LineRow {...props} />;
});

/**
 * One task, one line: a ring, the title, the few facts that matter now and
 * who has it. In a narrow list (a phone, a column) the facts move under the
 * title, so the title keeps its width; every tap target there is at least
 * 44 px high.
 */
function LineRow(props: TaskRowProps) {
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
    selected,
  } = row;
  const { assignee, actions, needsYou = false, holds = 0, onExtend } = props;
  return (
    <RowFrame
      row={row}
      menu={!!actions}
      onHover={props.onHover}
      className="min-h-(--row-narrow) grid-cols-[20px_minmax(0,1fr)_auto] gap-x-[13px] rounded-[12px] px-3.5 py-1.75 @min-[560px]:min-h-(--row) @min-[560px]:grid-cols-[20px_minmax(0,1fr)_auto_auto] @min-[560px]:py-0.75 max-md:min-h-[calc(var(--row-narrow)+4px)] max-md:gap-x-3.5 max-md:pr-1.5"
    >
      {row.urgent && (
        <span
          role="img"
          aria-label={t("webViews.highPriority")}
          className="edge-glut absolute top-1/2 left-0 h-[22px] w-[3px] -translate-y-1/2 rounded-full"
        />
      )}
      <div className="max-md:row-span-2">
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
          className="text-[length:var(--row-text)] leading-[1.3] line-clamp-3 after:rounded-[12px] @min-[560px]:line-clamp-1 max-md:text-[length:calc(var(--row-text)+1px)]"
        />
        {task.status === "doing" && <TaskRunStatus task={task.num} />}
      </div>

      {/* Beside the title, or under it where there is no room. */}
      <div className="col-start-2 row-start-2 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 pt-0.5 text-[13.5px] leading-[18px] text-text-2 empty:hidden @min-[560px]:col-start-3 @min-[560px]:row-start-1 @min-[560px]:max-w-[46cqw] @min-[560px]:flex-nowrap @min-[560px]:justify-end @min-[560px]:pt-0">
        {holds > 0 && (
          <span className="shrink-0 font-medium text-glut-ink">
            {t("desks.holdsUp", { count: holds })}
          </span>
        )}
        {task.status === "review" && !needsYou && (
          <span className="shrink-0 font-medium text-glut-ink">
            {t("webTasks.statusReviewShort")}
          </span>
        )}
        {blocker && (
          <span
            title={blocker}
            className="min-w-0 truncate text-bernstein @max-[560px]:line-clamp-2 @max-[560px]:whitespace-normal @max-[560px]:[overflow-wrap:anywhere]"
          >
            <span className="sr-only">{t("webViews.blockedPrefix")}</span>
            {blocker}
          </span>
        )}
        {task.decision && (
          <span className="min-w-0 truncate text-bernstein @max-[560px]:whitespace-normal">
            {decisionLabel(t, task.decision)}
          </span>
        )}
        {/* The ring and the face say it; the words are for a narrow list. */}
        {working && !blocker && !task.decision && (
          <span className="shrink-0 @min-[560px]:sr-only">
            {working.handle} {t("webTasks.agentWorking")}
          </span>
        )}
        {draftOf && !blocker && (
          <span className="min-w-0 truncate">
            {t("webTasks.draftBy", { actor: draftOf.handle })}
          </span>
        )}
        {row.time &&
          props.timingActors?.map((actor) => (
            <span
              key={actor.id}
              title={t("webTasks.timerRunningBy", { name: actor.name })}
              className="inline-flex shrink-0 items-center gap-1"
            >
              <span className="size-1.5 rounded-full bg-lamp" />
              <Avatar actor={actor} size="xs" />
            </span>
          ))}
        <FieldMeta task={task} />
        {project && (
          <span className="min-w-0 truncate" title={project.name}>
            {project.name}
          </span>
        )}
        {planned && (
          <span className="shrink-0">
            {t("webViews.planned", { date: planned })}
          </span>
        )}
        {due && (
          <span
            title={
              task.dueOn
                ? t("webTasks.dueOnDate", { date: task.dueOn })
                : undefined
            }
            className={cx(
              "tabular shrink-0 whitespace-nowrap",
              overdue
                ? "font-medium text-glut-ink"
                : dueIsToday && "font-medium text-text",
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
          <span
            className={cx(
              "tabular shrink-0 whitespace-nowrap",
              expiring <= 1 && "font-medium text-glut-ink",
            )}
          >
            {expiryPhrase(expiring, language)}
          </span>
        )}
        {expiring !== null && onExtend && !row.leaving && (
          <Button
            size="sm"
            variant="secondary"
            // Always there once it is urgent, and wherever nothing hovers.
            className={cx(
              "relative z-10 h-7 px-2.5 text-[12.5px]",
              expiring > 1 &&
                !selected &&
                "pointer-fine:hidden pointer-fine:group-hover:inline-flex",
            )}
            onClick={(event) => {
              event.stopPropagation();
              onExtend(task);
            }}
          >
            {t("webTasks.keepSevenDays")}
          </Button>
        )}
      </div>

      {/* Who has it; under the pointer the same place holds the menu. */}
      <div className="relative col-start-3 row-span-2 row-start-1 flex min-w-6 shrink-0 items-center justify-end gap-1 @min-[560px]:col-start-4 @min-[560px]:row-span-1">
        {!props.hideAssignee && (
          <span
            className={cx(
              "transition-opacity duration-100",
              !!actions &&
                "pointer-fine:group-hover:opacity-0 pointer-fine:group-has-[[data-popup-open]]:opacity-0",
              !!actions && selected && "pointer-fine:opacity-0",
            )}
          >
            {assignee ? (
              <Avatar
                actor={assignee}
                size="sm"
                me={assignee.handle === props.meHandle}
              />
            ) : (
              <span
                className="block size-6 rounded-full border border-dashed border-contrast/30"
                title={t("webViews.unassigned")}
              />
            )}
          </span>
        )}
        {actions && (
          <RowMenu
            row={row}
            className="duration-100 pointer-fine:absolute pointer-fine:top-1/2 pointer-fine:-right-1 pointer-fine:-translate-y-1/2"
          >
            {actions}
          </RowMenu>
        )}
      </div>
    </RowFrame>
  );
}
