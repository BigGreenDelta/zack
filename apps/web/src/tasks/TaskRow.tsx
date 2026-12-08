import { memo, type ReactNode } from "react";
import { useAreaOn } from "../shell/areas";
import { duration } from "../time/model";
import { TaskTimerButton } from "../time/Timer";
import { ActorName, Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { IconMic, WeightGlyph } from "../ui/icons";
import { type RingState, ringState, StateRing } from "../ui/StateRing";
import { TaskRunStatus } from "./AgentRuns";
import {
  type Actor,
  daysLeft,
  dueLabel,
  type Project,
  sideLabel,
  type TaskCard,
  weightLabel,
} from "./model";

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
        onClick?.();
      }}
      className="relative z-10 -m-2 grid size-[38px] shrink-0 place-items-center rounded-full outline-none focus-visible:outline-solid max-sm:-m-2.5 max-sm:size-12 max-sm:[--ring:28px]"
    >
      <StateRing state={done ? "done" : (state ?? ringState({ status }))} />
    </button>
  );
}

/** What the weight glyph means, on hover. */
const weightMeaning: Record<TaskCard["weight"], string> = {
  easy: "kann ein Agent erledigen",
  hard: "braucht einen Menschen",
  big: "braucht die Freigabe des Inhabers",
};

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
  /** The project's bead hue (see ui/hue.ts). */
  hue?: string;
  meHandle?: string;
  timingActors?: Actor[];
  onOpen: (task: TaskCard) => void;
  onCheck: (task: TaskCard) => void;
  onHover?: (task: TaskCard) => void;
  /** Extra controls at the far right, shown on hover, selection and touch. */
  actions?: ReactNode;
};

/**
 * One task, one row: a headline and a ring. The ring carries the state, the
 * second line names the project (with its bead) and what holds the task up,
 * and the right edge keeps at most the date, the assignee and the weight.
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
  hue,
  meHandle,
  timingActors,
  onOpen,
  onCheck,
  onHover,
  actions,
}: TaskRowProps) {
  const time = useAreaOn("time");
  const draft = task.status === "draft";
  const high = task.priority === "high" && !draft;
  const agentMade = creator?.kind === "agent";
  const showProject = !hideProject && project;
  const done = leaving || task.status === "done";
  const ring = ringState(task);
  const working = ring === "agent" && assignee;
  const second =
    showProject ||
    agentMade ||
    task.blocker ||
    working ||
    (time && (task.trackedSeconds > 0 || task.timing.length > 0));
  const expiring =
    task.status === "backlog" && task.expiresAt
      ? daysLeft(task.expiresAt)
      : null;
  const due = task.dueOn && expiring === null ? dueLabel(task.dueOn) : null;
  return (
    <div className={leaving ? "row-leaving" : undefined}>
      <div
        data-task={task.num}
        onPointerEnter={onHover ? () => onHover(task) : undefined}
        className={cx(
          "group relative grid min-h-[52px] grid-cols-[22px_minmax(0,1fr)_auto] items-center gap-x-3.5 rounded-card py-1.5 pr-3.5 pl-4 transition-[background-color] duration-150 ease-out select-none max-sm:min-h-[64px] max-sm:grid-cols-[28px_minmax(0,1fr)_auto] max-sm:items-start max-sm:rounded-[18px] max-sm:py-2.5 max-sm:pr-3 max-sm:pl-3.5",
          // Urgency lights the row from its edge.
          high &&
            !selected &&
            "bg-[linear-gradient(90deg,rgb(255_111_74/0.13),transparent_34%)]",
          selected ? "glass-lit" : "hover-fine:bg-fill-1 active:bg-fill-1",
          // A draft is not real yet: dashed and a little quieter.
          draft &&
            "before:pointer-events-none before:absolute before:inset-x-0 before:inset-y-0.5 before:rounded-[inherit] before:border before:border-dashed before:border-[rgb(190_200_255/0.4)]",
        )}
      >
        {high && (
          <span
            role="img"
            aria-label="Hohe Priorität"
            className="edge-glut absolute top-1/2 left-0 h-[26px] w-[3px] -translate-y-1/2 rounded-full max-sm:top-4 max-sm:h-[30px] max-sm:translate-y-0"
          />
        )}
        <TaskCheck
          status={task.status}
          state={ring}
          done={done}
          label={draft ? "Entwurf öffnen" : "Als erledigt markieren"}
          onClick={() => (draft ? onOpen(task) : onCheck(task))}
        />
        <div className="min-w-0">
          <button
            type="button"
            tabIndex={selected ? 0 : -1}
            aria-current={selected || undefined}
            data-row-open
            onClick={() => onOpen(task)}
            className={cx(
              "block max-w-full truncate text-left text-title outline-none after:absolute after:inset-0 after:rounded-[inherit] focus-visible:after:outline-2 focus-visible:after:outline-strom max-sm:line-clamp-3 max-sm:text-[17.5px] max-sm:leading-[22px] max-sm:break-words max-sm:whitespace-normal max-sm:text-pretty",
              done
                ? "strike w-fit text-text-3"
                : draft
                  ? "w-full font-normal text-white/85"
                  : "w-full font-medium text-text",
            )}
          >
            {task.voiceFileId && (
              <span
                className="mr-1.5 inline-flex align-[-1px] text-text-2"
                title="Sprachnotiz"
              >
                <IconMic size={14} />
                <span className="sr-only">Sprachnotiz: </span>
              </span>
            )}
            {task.title}
          </button>
          {second ? (
            <p className="mt-[3px] flex min-w-0 items-center gap-x-[7px] text-[13px] leading-[17px] text-text-2 max-sm:mt-1 max-sm:flex-wrap max-sm:gap-y-0.5 max-sm:text-[14px] max-sm:leading-[18px]">
              {showProject && (
                <span className="flex min-w-0 shrink items-center gap-[7px]">
                  <Bead hue={hue} />
                  <span className="truncate">{project.name}</span>
                </span>
              )}
              {time && task.trackedSeconds > 0 && (
                <span className="font-mono tabular-nums text-text-3">
                  {duration(task.trackedSeconds)}
                </span>
              )}
              {time &&
                timingActors?.map((actor) => (
                  <span
                    key={actor.id}
                    title={`Timer läuft · ${actor.name}`}
                    className="inline-flex items-center gap-1"
                  >
                    <span className="size-1.5 rounded-full bg-strom" />
                    <Avatar actor={actor} size="xs" />
                  </span>
                ))}
              {/* The side qualifies the project: shown with it, for both
                  sides; inside a side's own column it would only repeat. */}
              {showProject && task.side && (
                <span className="shrink-0 text-[11.5px] font-semibold text-text-2">
                  {sideLabel[task.side]}
                </span>
              )}
              {task.blocker && (
                <span className="min-w-0 truncate text-bernstein max-sm:whitespace-normal">
                  <span className="sr-only">Blockiert: </span>
                  {task.blocker}
                </span>
              )}
              {working && !task.blocker && (
                <span className="flex shrink-0 items-center gap-[7px] text-[#cfe0ff]">
                  <span className="font-mono text-[0.9em]">
                    {assignee.handle}
                  </span>
                  arbeitet daran
                  <span className="livebar" aria-hidden="true" />
                </span>
              )}
              {agentMade && !working && !task.blocker && (
                <ActorName actor={creator} className="shrink-0" />
              )}
            </p>
          ) : null}
          {task.status === "doing" && <TaskRunStatus task={task.num} />}
        </div>
        <div className="flex shrink-0 items-center gap-2.5 text-meta text-text-2 max-sm:pt-0.5 max-sm:text-[14px]">
          {draft && <Chip tone="draft">Entwurf</Chip>}
          {task.status === "review" && <Chip tone="gold">Freigabe</Chip>}
          {due && (
            <span
              className={cx(
                "tabular whitespace-nowrap",
                due === "Heute" &&
                  "rounded-full bg-fill-3 px-[9px] py-[3px] font-semibold text-text shadow-[inset_0_1px_0_rgb(255_255_255/0.14)]",
              )}
            >
              {due}
            </span>
          )}
          {expiring !== null && (
            <span
              className={cx(
                "tabular whitespace-nowrap",
                expiring <= 1 && "font-medium text-glut",
              )}
            >
              {expiring === 0 ? (
                "läuft heute ab"
              ) : (
                <>
                  <span className="max-sm:hidden">noch </span>
                  {expiring} {expiring === 1 ? "Tag" : "Tage"}
                </>
              )}
            </span>
          )}
          {!hideAssignee &&
            (assignee ? (
              <Avatar
                actor={assignee}
                size="xs"
                me={assignee.handle === meHandle}
              />
            ) : (
              <span
                className="size-5 rounded-full border border-dashed border-white/30"
                title="Niemand zugewiesen"
              />
            ))}
          <span
            title={`${weightLabel[task.weight]}: ${weightMeaning[task.weight]}`}
            className="text-text-3 max-sm:hidden"
          >
            <WeightGlyph weight={task.weight} />
            <span className="sr-only">Gewicht {weightLabel[task.weight]}</span>
          </span>
          {!leaving && (
            <div className="relative z-10 -my-1 pointer-fine:opacity-0 pointer-fine:group-hover:opacity-100 pointer-fine:focus-within:opacity-100">
              <TaskTimerButton task={task} compact />
            </div>
          )}
          {actions && (
            <div
              className={cx(
                "relative z-10 -my-1 flex items-center transition-opacity duration-150 pointer-fine:opacity-0 pointer-fine:group-hover:opacity-100 pointer-fine:focus-within:opacity-100 pointer-fine:has-[[data-popup-open]]:opacity-100",
                selected && "pointer-fine:opacity-100",
              )}
            >
              {actions}
            </div>
          )}
        </div>
      </div>
    </div>
  );
});
