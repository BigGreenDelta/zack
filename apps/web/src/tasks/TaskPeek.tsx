import { Dialog as Base } from "@base-ui/react/dialog";
import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef } from "react";
import { useLanguage, useT } from "../i18n";
import { useScope, useShortcut } from "../keyboard/registry";
import type { ShortcutId } from "../keyboard/shortcuts";
import { useActors, useProjects } from "../shell/data";
import { ActorName, Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import {
  IconBacklog,
  IconBlock,
  IconCalendar,
  IconCheck,
  IconClose,
  IconForward,
  IconToday,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { takeModal } from "../ui/Toast";
import { useTaskActions } from "./actions";
import { statusShortKey } from "./labels";
import {
  dueLabel,
  dueWord,
  isoDate,
  offersStatus,
  type TaskCard,
  taskId,
  timeAgo,
} from "./model";
import { commentsQuery } from "./panel/Comments";
import { standFields } from "./panel/Stand";
import { useTask } from "./queries";

/** Is the key press meant for a field or a control that owns Space? */
export function ownsSpace(target: EventTarget | null) {
  const element = target as Partial<HTMLElement> | null;
  return (
    !!element &&
    (!!element.isContentEditable ||
      (typeof element.matches === "function" && element.matches(spaceOwners)))
  );
}
const spaceOwners =
  "input, textarea, select, summary, button, [role='combobox'], [role='checkbox'], [role='switch'], [role='menuitem']";

/** Which quick actions the peek offers for a status (the same rules as the lists). */
export function peekActions(status: TaskCard["status"]) {
  return {
    done: offersStatus(status, "done"),
    // Like the row menu: only a backlog task moves to today (a started one would pause).
    today: status === "backlog",
    backlog: status !== "backlog" && offersStatus(status, "backlog"),
  };
}

/** Only the hand-off lines that say where to carry on. */
const peekStand = ["next", "where", "open"] as const;

/**
 * Space on a row: a look at the task without leaving the list. Everything the
 * row already knows shows on the first frame; the description, the Stand and
 * the latest comments fill in from the cache or the network. Space or Esc
 * closes it, Enter opens the full panel, X/H/B act and close.
 */
export function TaskPeek({
  task,
  onClose,
  onOpen,
}: {
  task: TaskCard;
  onClose: () => void;
  onOpen: (task: TaskCard) => void;
}) {
  const t = useT();
  const language = useLanguage();
  const actors = useActors();
  const projects = useProjects();
  const actions = useTaskActions();
  const detail = useTask(task.num).data;
  const { data: thread } = useQuery(commentsQuery(task.num));
  const popup = useRef<HTMLDivElement>(null);
  useScope("modal", true);
  useEffect(() => takeModal(), []);

  // Space closes from anywhere inside, before a focused button can take it.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== " " || event.isComposing) return;
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey)
        return;
      if (
        event.target instanceof HTMLElement &&
        (event.target.isContentEditable ||
          event.target.matches("input, textarea, select"))
      )
        return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) onClose();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  const act = (run: () => unknown) => () => {
    onClose();
    void run();
  };
  const {
    done: canDone,
    today: canToday,
    backlog: canBacklog,
  } = peekActions(task.status);
  const done = act(() => actions.complete(task));
  const today = act(() =>
    actions.setStatus(task, "todo", t("webTasks.movedToToday")),
  );
  const backlog = act(() => actions.toBacklog(task));
  const open = () => {
    onClose();
    onOpen(task);
  };
  const keys = { scope: "modal" as const };
  useShortcut("list.open", open, keys);
  useShortcut("task.done", () => canDone && done(), keys);
  useShortcut("task.today", () => canToday && today(), keys);
  useShortcut("task.backlog", () => canBacklog && backlog(), keys);

  const assignee = task.assignee
    ? actors.byHandle.get(task.assignee)
    : undefined;
  const project = task.project ? projects.bySlug.get(task.project) : undefined;
  const blocker = detail?.blocker ?? task.blocker;
  const body = detail?.body?.trim();
  const stand = detail?.stand;
  const standLines = stand ? peekStand.filter((key) => stand[key]) : [];
  const comments = (thread ?? [])
    .filter((comment) => comment.kind !== "suggestion")
    .slice(0, 3)
    .reverse();
  const closed = task.status === "done" || task.status === "trash";
  const overdue = !!task.dueOn && task.dueOn < isoDate(new Date()) && !closed;
  const when = task.dueOn
    ? t("webTasks.dueOnShort", {
        date: dueWord(task.dueOn, undefined, language),
      })
    : task.plannedOn && !closed
      ? dueLabel(task.plannedOn, undefined, language)
      : null;

  return (
    <Base.Root open onOpenChange={(next) => !next && onClose()}>
      <Base.Portal>
        <Base.Backdrop className="fixed inset-0 z-40 bg-scrim/55 transition-opacity duration-150 ease-out data-[starting-style]:opacity-0" />
        <Base.Popup
          ref={popup}
          initialFocus={popup}
          className={cx(
            "phone-sheet glass-sheet peek-sheet rim fixed top-1/2 left-1/2 z-50 flex max-h-[80dvh] w-[calc(100vw-24px)] max-w-[560px] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-window text-text outline-none",
            "max-sm:top-auto max-sm:bottom-[calc(12px+var(--safe-bottom,0px))] max-sm:translate-y-0 max-sm:rounded-[28px]",
            // Opened by a key many times a day: a 120 ms settle, never a wait.
            "origin-center transition-[opacity,scale] duration-[120ms] ease-[var(--ease-out)] data-[starting-style]:scale-[0.985] data-[starting-style]:opacity-0 motion-reduce:transition-opacity motion-reduce:data-[starting-style]:scale-100",
          )}
        >
          <header className="flex shrink-0 flex-wrap items-center gap-x-2 gap-y-1.5 px-5 pt-4 pr-14 text-meta text-text-2">
            <span className="font-mono text-[12.5px] text-text-3 tabular">
              {taskId(task.num)}
            </span>
            <Chip
              tone={
                task.status === "draft"
                  ? "draft"
                  : task.status === "review"
                    ? "gold"
                    : task.status === "done"
                      ? "ok"
                      : "default"
              }
              className={cx(task.status === "doing" && "tone-strom text-text")}
            >
              {t(statusShortKey[task.status])}
            </Chip>
            {project && (
              <span className="inline-flex min-w-0 items-center gap-1.5">
                <Bead hue={projects.hue(project.slug)} />
                <span className="truncate">{project.name}</span>
              </span>
            )}
            {assignee && (
              <span className="inline-flex min-w-0 items-center gap-1.5">
                <Avatar actor={assignee} size="xs" />
                <ActorName actor={assignee} className="truncate" />
              </span>
            )}
            {when && (
              <span
                className={cx(
                  "glass-chip inline-flex h-[26px] items-center gap-1.5 rounded-full px-2.5 tabular",
                  overdue && "tone-glut text-glut-ink",
                )}
              >
                {task.dueOn ? (
                  <IconCalendar size={13} />
                ) : (
                  <IconToday size={13} />
                )}
                {when}
              </span>
            )}
          </header>
          <Base.Close
            data-own-enter
            aria-label={t("common.close")}
            title={t("webUi.closeEsc")}
            className="press glass-chip absolute top-3 right-3 z-10 grid size-9 place-items-center rounded-full text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid max-sm:size-11"
          >
            <IconClose size={15} />
          </Base.Close>
          <Base.Title className="shrink-0 px-5 pt-2.5 pb-1 text-panel leading-tight font-semibold text-balance wrap-anywhere line-clamp-3">
            {task.title}
          </Base.Title>

          <div className="scroll-fade flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto overscroll-contain px-5 pt-2 pb-4">
            {blocker && (
              <p className="tone-bernstein flex items-start gap-2 rounded-[14px] px-3.5 py-2.5 text-body text-text">
                <IconBlock
                  size={15}
                  className="mt-[3px] shrink-0 text-bernstein"
                />
                <span className="min-w-0 wrap-anywhere">
                  <span className="font-semibold text-bernstein">
                    {t("webViews.blockedPrefix")}
                  </span>
                  {blocker}
                </span>
              </p>
            )}

            {stand && standLines.length > 0 && (
              <section className="glass-tile grid gap-1.5 rounded-[16px] px-3.5 py-3">
                <h3 className="flex items-baseline justify-between gap-2 text-meta font-semibold text-text">
                  {t("webTasks.standHeading")}
                  <time
                    dateTime={stand.at}
                    className="font-normal text-text-3 tabular"
                  >
                    {timeAgo(stand.at, undefined, language)}
                  </time>
                </h3>
                <dl className="grid gap-1">
                  {standLines.map((key) => (
                    <div
                      key={key}
                      className="grid grid-cols-[minmax(0,7.5rem)_minmax(0,1fr)] gap-x-3 text-meta max-sm:grid-cols-1"
                    >
                      <dt className="truncate text-text-3">
                        {t(standFields[key].label)}
                      </dt>
                      <dd className="line-clamp-2 text-text wrap-anywhere">
                        {stand[key]}
                      </dd>
                    </div>
                  ))}
                </dl>
              </section>
            )}

            {body && (
              <p className="max-h-36 shrink-0 overflow-y-auto text-body whitespace-pre-wrap text-text-2 wrap-anywhere">
                {body}
              </p>
            )}

            {comments.length > 0 && (
              <section className="grid gap-2">
                <h3 className="text-meta font-semibold text-text-2">
                  {t("webTasks.commentsHeading")}
                </h3>
                <ol className="grid gap-1.5">
                  {comments.map((comment) => {
                    const author = actors.byHandle.get(comment.author);
                    const agent = comment.actorKind === "agent";
                    return (
                      <li
                        key={comment.id}
                        className={cx(
                          "grid grid-cols-[20px_minmax(0,1fr)] gap-x-2.5 rounded-[12px] px-2.5 py-2",
                          agent
                            ? "shadow-[inset_0_0_0_1px_var(--color-line-strong)] bg-fill-1"
                            : "",
                        )}
                      >
                        {author ? (
                          <Avatar actor={author} size="xs" />
                        ) : (
                          <span />
                        )}
                        <div className="min-w-0">
                          <p className="flex items-baseline gap-2 text-meta">
                            {author ? (
                              <ActorName
                                actor={author}
                                className="font-semibold text-text"
                              />
                            ) : (
                              <span>{comment.author}</span>
                            )}
                            <time
                              dateTime={comment.createdAt}
                              className="text-[12px] text-text-3 tabular"
                            >
                              {timeAgo(comment.createdAt, undefined, language)}
                            </time>
                          </p>
                          <p className="line-clamp-2 text-meta whitespace-pre-wrap text-text-2 wrap-anywhere">
                            {comment.body}
                          </p>
                        </div>
                      </li>
                    );
                  })}
                </ol>
              </section>
            )}
          </div>

          <footer
            data-own-enter
            className="flex shrink-0 flex-wrap items-center gap-1.5 border-t border-line px-4 pt-3 pb-[max(12px,var(--safe-bottom,0px))]"
          >
            {canDone && (
              <PeekAction
                icon={<IconCheck size={15} />}
                label={t("labels.statusDone")}
                shortcut="task.done"
                onClick={done}
              />
            )}
            {canToday && (
              <PeekAction
                icon={<IconToday size={15} />}
                label={t("nav.today")}
                shortcut="task.today"
                onClick={today}
              />
            )}
            {canBacklog && (
              <PeekAction
                icon={<IconBacklog size={15} />}
                label={t("nav.backlog")}
                shortcut="task.backlog"
                onClick={backlog}
              />
            )}
            <PeekAction
              icon={<IconForward size={15} />}
              label={t("webKeyboard.open")}
              shortcut="list.open"
              onClick={open}
              lit
            />
          </footer>
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}

function PeekAction({
  icon,
  label,
  shortcut,
  onClick,
  lit = false,
}: {
  icon: ReactNode;
  label: string;
  shortcut: ShortcutId;
  onClick: () => void;
  lit?: boolean;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cx(
        "inline-flex h-9 items-center gap-2 rounded-full pr-2 pl-3 text-meta font-medium text-text outline-none transition-[background-color,scale] duration-100 ease-out active:scale-[0.975] focus-visible:outline-solid motion-reduce:active:scale-100 motion-reduce:active:opacity-80 max-sm:h-11 max-sm:pr-3.5 pointer-coarse:h-11",
        lit
          ? "tone-strom ml-auto text-strom-ink"
          : "glass-chip hover-fine:bg-fill-2",
      )}
    >
      {icon}
      {label}
      <Kbd shortcut={shortcut} />
    </button>
  );
}
