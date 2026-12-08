import { memo, type ReactNode } from "react";
import { ActorName, Avatar } from "../ui/Avatar";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { IconCheck, IconMic, WeightGlyph } from "../ui/icons";
import { MetalFill } from "../ui/Metal";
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

/** The round check. Fills on done, half-fills while in progress. */
export function TaskCheck({
  status,
  done = false,
  onClick,
  label,
}: {
  status: TaskCard["status"];
  done?: boolean;
  onClick?: () => void;
  label: string;
}) {
  const draft = status === "draft";
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-label={label}
      onClick={(event) => {
        event.stopPropagation();
        onClick?.();
      }}
      className="group/check relative z-10 -m-1.5 flex size-[30px] shrink-0 items-center justify-center rounded-full outline-none"
    >
      <span
        className={cx(
          "flex size-[18px] items-center justify-center rounded-full border-[1.5px] transition-[background-color,border-color] duration-150",
          done
            ? "border-ok bg-ok text-bg"
            : draft
              ? "border-dashed border-text-3"
              : status === "review"
                ? "border-gold/70"
                : "border-text-3 group-hover/check:border-text-2",
        )}
      >
        {done ? (
          <IconCheck size={12} strokeWidth={2.2} />
        ) : status === "doing" ? (
          <span className="size-2 rounded-full bg-[conic-gradient(var(--color-chrome)_0_50%,transparent_50%)]" />
        ) : !draft ? (
          <IconCheck
            size={11}
            strokeWidth={2}
            className="text-text-3 opacity-0 transition-opacity duration-150 group-hover/check:opacity-100"
          />
        ) : null}
      </span>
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
  onOpen: (task: TaskCard) => void;
  onCheck: (task: TaskCard) => void;
  onHover?: (task: TaskCard) => void;
  /** Extra controls at the far right, shown on hover, selection and touch. */
  actions?: ReactNode;
};

/**
 * One task, one row: check, title, an optional quiet second line, and at most
 * three quiet things at the right (side dot, assignee, weight).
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
  onOpen,
  onCheck,
  onHover,
  actions,
}: TaskRowProps) {
  const draft = task.status === "draft";
  const high = task.priority === "high" && !draft;
  const agentMade = creator?.kind === "agent";
  const showProject = !hideProject && project;
  const second = showProject || agentMade;
  const expiring =
    task.status === "backlog" && task.expiresAt
      ? daysLeft(task.expiresAt)
      : null;
  return (
    <div className={leaving ? "row-leaving" : undefined}>
      <div
        data-task={task.num}
        onPointerEnter={onHover ? () => onHover(task) : undefined}
        className={cx(
          "group relative flex min-h-[52px] items-center gap-3 rounded-card border py-2 pr-3 pl-3.5 select-none",
          draft
            ? "border-dashed border-text-3/45 opacity-70"
            : "border-transparent",
          selected
            ? "border-line-strong bg-surface"
            : "hover-fine:bg-white/[0.025]",
          draft && selected && "border-text-3/80 opacity-100",
        )}
      >
        {high && !task.blocker && (
          <MetalFill
            kind="gold"
            label="Hohe Priorität"
            className="absolute top-2.5 bottom-2.5 left-0 w-[3px] rounded-full"
          />
        )}
        {task.blocker && (
          <span
            aria-hidden="true"
            className="absolute top-2.5 bottom-2.5 left-0 w-[3px] rounded-full bg-warn"
          />
        )}
        <TaskCheck
          status={task.status}
          done={leaving || task.status === "done"}
          label={draft ? "Entwurf öffnen" : "Als erledigt markieren"}
          onClick={() => (draft ? onOpen(task) : onCheck(task))}
        />
        <div className="min-w-0 flex-1">
          <button
            type="button"
            tabIndex={selected ? 0 : -1}
            aria-current={selected || undefined}
            onClick={() => onOpen(task)}
            className={cx(
              "block w-full truncate text-left text-body font-medium outline-none max-sm:line-clamp-2 max-sm:whitespace-normal max-sm:break-words after:absolute after:inset-0 after:rounded-card focus-visible:after:ring-2 focus-visible:after:ring-chrome/50",
              leaving ? "text-text-2" : "text-text",
            )}
          >
            {task.voiceFileId && (
              <span
                className="mr-1.5 inline-flex align-middle text-text-3"
                title="Sprachnotiz"
              >
                <IconMic size={13} />
                <span className="sr-only">Sprachnotiz: </span>
              </span>
            )}
            {task.title}
          </button>
          {task.blocker ? (
            <p className="truncate text-meta text-warn">
              <span className="sr-only">Blockiert: </span>
              {task.blocker}
            </p>
          ) : second ? (
            <p className="flex min-w-0 items-center gap-1.5 truncate text-meta text-text-2">
              {showProject && <span className="truncate">{project.name}</span>}
              {showProject && agentMade && (
                <span aria-hidden="true" className="text-text-3">
                  ·
                </span>
              )}
              {agentMade && (
                <ActorName actor={creator} className="shrink-0 text-text-2" />
              )}
            </p>
          ) : null}
          {task.status === "doing" && <TaskRunStatus task={task.num} />}
        </div>
        <div className="flex shrink-0 items-center gap-2.5">
          {draft && <Chip tone="draft">Entwurf</Chip>}
          {task.status === "review" && <Chip tone="gold">Freigabe</Chip>}
          {task.dueOn && expiring === null && (
            <span className="tabular text-meta whitespace-nowrap text-text-2">
              {dueLabel(task.dueOn)}
            </span>
          )}
          {expiring !== null && (
            <span
              className={cx(
                "tabular text-meta whitespace-nowrap",
                expiring <= 1 ? "text-danger" : "text-text-2",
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
          {task.side && (
            <MetalFill
              kind={task.side === "sales" ? "rose" : "gunmetal"}
              label={sideLabel[task.side]}
              className="size-1.5 rounded-full"
            />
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
                className="size-5 rounded-full border border-dashed border-text-3/60"
                title="Niemand zugewiesen"
              />
            ))}
          <span title={weightLabel[task.weight]} className="text-text-3">
            <WeightGlyph weight={task.weight} />
            <span className="sr-only">Gewicht {weightLabel[task.weight]}</span>
          </span>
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
