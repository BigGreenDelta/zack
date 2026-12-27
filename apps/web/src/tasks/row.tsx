import { useLocation } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { useAreaOn } from "../shell/areas";
import { cx } from "../ui/cx";
import { IconMic } from "../ui/icons";
import { type RingState, ringState, StateRing } from "../ui/StateRing";
import { useSwipe } from "../ui/useSwipe";
import { useTaskKeyLookup } from "./key-index";
import { blockerText } from "./labels";
import {
  type Actor,
  daysLeft,
  dueLabel,
  dueWord,
  isoDate,
  type Project,
  type TaskCard,
} from "./model";
import { RowMenuContext } from "./TaskRowMenu";
import { useListSelection } from "./useTaskSelection";

/**
 * What a task's row is in both designs: what it says about the task, how it
 * opens, swipes and shows its menu. How it is laid out is `TaskRow.tsx` (one
 * line) and `classic/TaskRow.tsx` (a headline with a line under it).
 */

const ringBox =
  "relative z-10 -m-2 grid size-[38px] shrink-0 place-items-center rounded-full pointer-coarse:size-11 glass:[--ring:20px] glass:max-md:-m-2.5 glass:max-md:size-11 glass:max-md:[--ring:22px] glass:pointer-coarse:-m-2.5 classic:max-sm:size-11 classic:max-sm:[--ring:26px]";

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
  const ring = (
    <StateRing state={done ? "done" : (state ?? ringState({ status }))} />
  );
  // Only to be read: the ring shows the state and is no button.
  if (!onClick)
    return <span className={`pointer-events-none ${ringBox}`}>{ring}</span>;
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-label={label}
      onClick={(event) => {
        event.stopPropagation();
        if (event.detail <= 1) onClick?.();
      }}
      className={`${ringBox} outline-none focus-visible:outline-solid`}
    >
      {ring}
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
  /** The hue of the project's bead (ui/hue.ts), for Classic. */
  hue?: string | null;
  meHandle?: string;
  timingActors?: Actor[];
  /** It waits for you: the ring says so. */
  needsYou?: boolean;
  /** How many open tasks stand still until this one is done. */
  holds?: number;
  onOpen: (task: TaskCard) => void;
  /** Missing where the task may only be read. */
  onCheck?: (task: TaskCard) => void;
  onBacklog?: (task: TaskCard) => void;
  /** One-click keep for expiring backlog rows. */
  onExtend?: (task: TaskCard) => void;
  onHover?: (task: TaskCard) => void;
  /** Extra controls at the far right, shown on hover, selection and touch. */
  actions?: ReactNode;
};

/** Everything a row knows about its task, and how it is used. */
export function useRow({
  task,
  selected = false,
  leaving = false,
  hideProject = false,
  assignee,
  creator,
  project,
  needsYou = false,
  onOpen,
  onCheck,
  onBacklog,
}: TaskRowProps) {
  const multi = useListSelection();
  const keyFor = useTaskKeyLookup(!!task.blockedBy?.length);
  const t = useT();
  const language = useLanguage();
  const time = useAreaOn("time");
  const draft = task.status === "draft";
  const done = leaving || task.status === "done";
  // Blocked outranks urgent: nothing can move until the reason is gone.
  const blocker = done ? null : blockerText(t, task, keyFor);
  const ring = needsYou && !done ? "review" : ringState(task);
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
  const search = useLocation({ select: (location) => location.searchStr });
  const params = new URLSearchParams(search);
  params.set("t", String(task.num));
  const [menu, setMenu] = useState<"menu" | "sheet" | null>(null);
  const canSwipe = !draft && !done && task.status !== "trash";
  const swipe = useSwipe(
    (direction) => {
      if (!canSwipe) return;
      if (direction === "right") onCheck?.(task);
      else if (task.status !== "backlog") onBacklog?.(task);
    },
    () => setMenu("sheet"),
  );
  return {
    task,
    t,
    language,
    draft,
    done,
    leaving,
    selected,
    marked: !!multi?.ids.has(task.num),
    lit: multi?.ids.size ? !!multi.ids.has(task.num) : selected,
    blocker,
    urgent: task.priority === "high" && !draft && !blocker,
    ring,
    /** The agent that is at it right now. */
    working: ring === "agent" ? assignee : undefined,
    draftOf: draft && creator?.kind === "agent" ? creator : undefined,
    project: hideProject ? undefined : project,
    time,
    expiring,
    overdue,
    dueIsToday,
    due:
      showDue && task.dueOn ? dueLabel(task.dueOn, undefined, language) : null,
    // Only a day still to come: an older plan is what "Von gestern" is about.
    planned:
      task.plannedOn &&
      task.plannedOn > today &&
      task.status !== "done" &&
      task.status !== "trash"
        ? dueWord(task.plannedOn, undefined, language)
        : null,
    href: `?${params}`,
    menu,
    setMenu,
    multi,
    swipe,
    swipes: !!onBacklog,
    reveal:
      canSwipe &&
      (swipe.offset > 0 || (swipe.offset < 0 && task.status !== "backlog")),
    open: () => onOpen(task),
    check:
      draft || onCheck
        ? () => (draft ? onOpen(task) : onCheck?.(task))
        : undefined,
  };
}
type Row = ReturnType<typeof useRow>;

/** The row itself: what a swipe shows behind it, its menu, its ground. */
export function RowFrame({
  row,
  menu,
  onHover,
  className,
  children,
}: {
  row: Row;
  /** It has a menu: a right click opens it. */
  menu: boolean;
  onHover?: (task: TaskCard) => void;
  className: string;
  children: ReactNode;
}) {
  const { t, swipe, swipes, reveal, leaving, marked } = row;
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
        {...(swipes && swipe.handlers)}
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
            !menu ||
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
          row.setMenu("menu");
        }}
        tabIndex={-1}
        role="option"
        aria-selected={marked}
        data-task={row.task.num}
        onPointerEnter={onHover ? () => onHover(row.task) : undefined}
        className={cx(
          "group relative grid items-center transition-[background-color,scale] duration-150 ease-out select-none",
          className,
          swipes && "[touch-action:pan-y_pinch-zoom]",
          // The row gives under the press; never while it follows a swipe.
          swipe.offset === 0 && !leaving && "active:scale-[0.99]",
          row.lit ? "glass-lit" : "hover-fine:bg-fill-1 active:bg-fill-1",
        )}
      >
        {children}
      </div>
    </div>
  );
}

/** The title: a link over the whole row, its words free to be selected. */
export function RowTitle({ row, className }: { row: Row; className: string }) {
  const { t, task } = row;
  return (
    <a
      href={row.href}
      draggable={false}
      tabIndex={row.selected ? 0 : -1}
      aria-current={row.selected || undefined}
      data-row-open
      onClick={(event) => {
        if (row.multi?.click(event, task.num)) return;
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
          row.open();
      }}
      className={cx(
        "block max-w-full text-left outline-none [overflow-wrap:break-word] hyphens-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:outline-strom",
        className,
        row.done
          ? "strike w-fit text-text-3"
          : row.draft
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
  );
}

/** The row's own controls. They keep their place; only the pointer lights them. */
export function RowMenu({
  row: { menu, setMenu, selected },
  className,
  children,
}: {
  row: Row;
  className: string;
  children: ReactNode;
}) {
  return (
    <div
      className={cx(
        "z-10 flex items-center transition-opacity pointer-fine:opacity-0 pointer-fine:group-hover:opacity-100 pointer-fine:focus-within:opacity-100 pointer-fine:has-[[data-popup-open]]:opacity-100",
        selected && "pointer-fine:opacity-100",
        className,
      )}
    >
      <RowMenuContext.Provider value={{ menu, setMenu }}>
        {children}
      </RowMenuContext.Provider>
    </div>
  );
}
