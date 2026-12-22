import { useLocation } from "@tanstack/react-router";
import { memo, type ReactNode, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { useAreaOn } from "../shell/areas";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconMic } from "../ui/icons";
import { type RingState, ringState, StateRing } from "../ui/StateRing";
import { useSwipe } from "../ui/useSwipe";
import { TaskRunStatus } from "./AgentRuns";
import { blockerText, decisionLabel } from "./labels";
import {
  type Actor,
  daysLeft,
  dueLabel,
  dueWord,
  expiryPhrase,
  isoDate,
  type Project,
  type TaskCard,
} from "./model";
import { RowMenuContext } from "./TaskRowMenu";
import { useListSelection } from "./useTaskSelection";

/**
 * The ring: it carries the state and is the button that completes the task.
 * `state` overrides what the status alone would say (blocked, agent at work).
 */
export function TaskCheck({
  status,
  done = false,
  state,
  onClick,
  label,
}: {
  status: TaskCard["status"];
  done?: boolean;
  state?: RingState;
  onClick?: () => void;
  label: string;
}) {
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-label={label}
      onClick={(event) => {
        event.stopPropagation();
        if (event.detail <= 1) onClick?.();
      }}
      className="relative z-10 -m-2 grid size-[38px] shrink-0 place-items-center rounded-full outline-none focus-visible:outline-solid [--ring:20px] max-md:-m-2.5 max-md:size-11 max-md:[--ring:22px] pointer-coarse:-m-2.5 pointer-coarse:size-11"
    >
      <StateRing state={done ? "done" : (state ?? ringState({ status }))} />
    </button>
  );
}

export type TaskRowProps = {
  task: TaskCard;
  selected?: boolean;
  /** The row was just completed and is animating out. */
  leaving?: boolean;
  /** Hide the assignee avatar (e.g. on "my" lists). */
  hideAssignee?: boolean;
  /** Hide the project name (e.g. on a project page). */
  hideProject?: boolean;
  assignee?: Actor;
  creator?: Actor;
  project?: Project;
  meHandle?: string;
  timingActors?: Actor[];
  /** It waits for you: the ring says so. */
  needsYou?: boolean;
  /** How many open tasks stand still until this one is done. */
  holds?: number;
  onOpen: (task: TaskCard) => void;
  onCheck: (task: TaskCard) => void;
  onBacklog?: (task: TaskCard) => void;
  /** One-click keep for expiring backlog rows. */
  onExtend?: (task: TaskCard) => void;
  onHover?: (task: TaskCard) => void;
  /** Extra controls at the far right, shown on hover, selection and touch. */
  actions?: ReactNode;
};

/**
 * One task, one line: a ring, the title, the few facts that matter now and
 * who has it. In a narrow list (a phone, a column) the facts move under the
 * title, so the title keeps its width; every tap target there is at least
 * 44 px high.
 */
export const TaskRow = memo(function TaskRow({
  task,
  selected = false,
  leaving = false,
  hideAssignee = false,
  hideProject = false,
  assignee,
  creator,
  project,
  meHandle,
  timingActors,
  needsYou = false,
  holds = 0,
  onOpen,
  onCheck,
  onBacklog,
  onExtend,
  onHover,
  actions,
}: TaskRowProps) {
  const multi = useListSelection();
  const marked = multi?.ids.has(task.num);
  const t = useT();
  const language = useLanguage();
  const time = useAreaOn("time");
  const draft = task.status === "draft";
  const high = task.priority === "high" && !draft;
  const agentMade = creator?.kind === "agent";
  const showProject = !hideProject && project;
  const done = leaving || task.status === "done";
  const blocker = done ? null : blockerText(t, task);
  const blocked = !!blocker;
  const urgent = high && !blocked;
  const ring = needsYou && !done ? "review" : ringState(task);
  const working = ring === "agent" && assignee;
  const today = isoDate(new Date());
  const expiring =
    task.status === "backlog" && task.expiresAt && !task.dueOn
      ? daysLeft(task.expiresAt)
      : null;
  const overdue =
    !!task.dueOn && task.dueOn < today && !done && task.status !== "trash";
  const dueIsToday = task.dueOn === today;
  const showDue =
    !!task.dueOn &&
    expiring === null &&
    (overdue || dueIsToday || task.status === "backlog");
  const due =
    showDue && task.dueOn ? dueLabel(task.dueOn, undefined, language) : null;
  // Only a day still to come: an older plan is what "Von gestern" is about.
  const planned =
    task.plannedOn &&
    task.plannedOn > today &&
    task.status !== "done" &&
    task.status !== "trash"
      ? dueWord(task.plannedOn, undefined, language)
      : null;
  const search = useLocation({ select: (location) => location.searchStr });
  const params = new URLSearchParams(search);
  params.set("t", String(task.num));
  const [menu, setMenu] = useState<"menu" | "sheet" | null>(null);
  const canSwipe = !draft && !done && task.status !== "trash";
  const swipe = useSwipe(
    (direction) => {
      if (!canSwipe) return;
      if (direction === "right") onCheck(task);
      else if (task.status !== "backlog") onBacklog?.(task);
    },
    () => setMenu("sheet"),
  );
  const reveal =
    canSwipe &&
    (swipe.offset > 0 || (swipe.offset < 0 && task.status !== "backlog"));

  return (
    <div
      className={cx(
        "@container relative",
        leaving && "row-leaving",
        swipe.offset !== 0 && "overflow-hidden",
      )}
    >
      {reveal && (
        <div
          aria-hidden="true"
          className={cx(
            "absolute inset-0 flex items-center rounded-card px-4 font-medium",
            swipe.offset > 0
              ? "bg-minze/25 justify-start"
              : "bg-fill-3 justify-end",
          )}
        >
          {swipe.offset > 0 ? t("labels.statusDone") : t("webTasks.toBacklog")}
        </div>
      )}
      <div
        {...(onBacklog && swipe.handlers)}
        style={
          swipe.offset
            ? {
                transform: `translateX(${swipe.offset * (reveal ? 1 : 0.18)}px)`,
                backgroundColor: "var(--color-bg)",
              }
            : undefined
        }
        onContextMenu={(event) => {
          if (
            !actions ||
            !event.currentTarget.contains(event.target as Node) ||
            window.getSelection()?.toString()
          )
            return;
          const target = event.target as Element;
          if (
            "pointerType" in event.nativeEvent &&
            event.nativeEvent.pointerType === "touch" &&
            target.closest("[data-row-open]")
          ) {
            event.preventDefault();
            return;
          }
          if (
            target.closest(
              "[data-task-title], a:not([data-row-open]), input, textarea",
            )
          )
            return;
          event.preventDefault();
          setMenu("menu");
        }}
        tabIndex={-1}
        role="option"
        aria-selected={!!marked}
        data-task={task.num}
        onPointerEnter={onHover ? () => onHover(task) : undefined}
        className={cx(
          "group relative grid min-h-[54px] grid-cols-[20px_minmax(0,1fr)_auto] items-center gap-x-[13px] rounded-[12px] px-3.5 py-[7px] transition-[background-color,scale] duration-150 ease-out select-none @min-[560px]:min-h-[42px] @min-[560px]:grid-cols-[20px_minmax(0,1fr)_auto_auto] @min-[560px]:py-[3px] max-md:min-h-[58px] max-md:gap-x-3.5 max-md:pr-1.5",
          onBacklog && "[touch-action:pan-y_pinch-zoom]",
          // The row gives under the press; never while it follows a swipe.
          swipe.offset === 0 && !leaving && "active:scale-[0.99]",
          (multi?.ids.size ? marked : selected)
            ? "glass-lit"
            : "hover-fine:bg-fill-1 active:bg-fill-1",
        )}
      >
        {urgent && (
          <span
            role="img"
            aria-label={t("webViews.highPriority")}
            className="edge-glut absolute top-1/2 left-0 h-[22px] w-[3px] -translate-y-1/2 rounded-full"
          />
        )}
        <div className="max-md:row-span-2">
          <TaskCheck
            status={task.status}
            state={ring}
            done={done}
            label={draft ? t("webTasks.openDraft") : t("webTasks.markDone")}
            onClick={() => (draft ? onOpen(task) : onCheck(task))}
          />
        </div>

        <div className="min-w-0">
          <a
            href={`?${params}`}
            draggable={false}
            tabIndex={selected ? 0 : -1}
            aria-current={selected || undefined}
            data-row-open
            onClick={(event) => {
              if (multi?.click(event, task.num)) return;
              if (
                event.ctrlKey ||
                event.metaKey ||
                event.shiftKey ||
                event.altKey ||
                event.button !== 0
              )
                return;
              event.preventDefault();
              if (
                event.detail <= 1 &&
                (!event.detail || !window.getSelection()?.toString())
              )
                onOpen(task);
            }}
            className={cx(
              "block max-w-full text-left text-[15.5px] leading-5 outline-none line-clamp-3 [overflow-wrap:break-word] hyphens-none after:absolute after:inset-0 after:rounded-[12px] focus-visible:after:outline-2 focus-visible:after:outline-strom @min-[560px]:line-clamp-1 max-md:text-[16.5px] max-md:leading-[21px]",
              done
                ? "strike w-fit text-text-3"
                : draft
                  ? "w-full font-normal text-contrast/85"
                  : "w-full font-medium text-text",
            )}
          >
            {task.voiceFileId && (
              <span
                className="mr-1.5 inline-flex align-[-1px] text-text-2"
                title={t("webTasks.voiceMemo")}
              >
                <IconMic size={14} />
                <span className="sr-only">{t("webTasks.voiceMemoPrefix")}</span>
              </span>
            )}
            <span
              data-task-title
              className="relative z-[1] [-webkit-touch-callout:none] pointer-fine:select-text"
            >
              {task.title}
            </span>
          </a>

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
              {assignee.handle} {t("webTasks.agentWorking")}
            </span>
          )}
          {draft && agentMade && !blocker && (
            <span className="min-w-0 truncate">
              {t("webTasks.draftBy", { actor: creator.handle })}
            </span>
          )}
          {time &&
            timingActors?.map((actor) => (
              <span
                key={actor.id}
                title={t("webTasks.timerRunningBy", { name: actor.name })}
                className="inline-flex shrink-0 items-center gap-1"
              >
                <span className="size-1.5 rounded-full bg-lamp" />
                <Avatar actor={actor} size="xs" />
              </span>
            ))}
          {showProject && (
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
          {expiring !== null && onExtend && !leaving && (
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
          {!hideAssignee && (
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
                  me={assignee.handle === meHandle}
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
            <div
              className={cx(
                "z-10 flex items-center transition-opacity duration-100 pointer-fine:absolute pointer-fine:top-1/2 pointer-fine:-right-1 pointer-fine:-translate-y-1/2 pointer-fine:opacity-0 pointer-fine:group-hover:opacity-100 pointer-fine:focus-within:opacity-100 pointer-fine:has-[[data-popup-open]]:opacity-100",
                selected && "pointer-fine:opacity-100",
              )}
            >
              <RowMenuContext.Provider value={{ menu, setMenu }}>
                {actions}
              </RowMenuContext.Provider>
            </div>
          )}
        </div>
      </div>
    </div>
  );
});
