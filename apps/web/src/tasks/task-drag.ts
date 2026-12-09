import {
  draggable,
  dropTargetForElements,
  monitorForElements,
} from "@atlaskit/pragmatic-drag-and-drop/element/adapter";
import { disableNativeDragPreview } from "@atlaskit/pragmatic-drag-and-drop/element/disable-native-drag-preview";
import { autoScrollForElements } from "@atlaskit/pragmatic-drag-and-drop-auto-scroll/element";
import {
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { useT } from "../i18n";
import { useMe, useProjects } from "../shell/data";
import { toast } from "../ui/Toast";
import type { TaskActions } from "./actions";
import { useTaskActions } from "./actions";
import { isoDate, type Side, type TaskCard } from "./model";

/**
 * The one drag layer for tasks. A task row, board card or team line is a
 * source (`bindTaskDrag`); Heute, Backlog, Pinnwand and the projects in the
 * rail, a person on Team, a board column and a product's Sales/Product side
 * are targets (`useTaskDrop`). Every drop maps to an existing operation with
 * its existing rules (`dropVerdict`), lands in one place (`land`) and is one
 * undoable action with the usual toast. Escape, or a drop anywhere else,
 * sends the task back and writes nothing. Native HTML5 drag (through
 * pragmatic-drag-and-drop), so mouse and touch take the same path.
 */

export type DragTask = Pick<
  TaskCard,
  | "num"
  | "title"
  | "status"
  | "assignee"
  | "project"
  | "plannedOn"
  | "side"
  | "weight"
>;

type BoardStatus = "backlog" | "todo" | "doing" | "review" | "done";

export type TaskDrop =
  | { kind: "today" }
  | { kind: "backlog" }
  | { kind: "pinboard" }
  | { kind: "project"; slug: string; name: string }
  | { kind: "person"; handle: string; name: string; agent: boolean }
  | { kind: "status"; status: BoardStatus; label: string }
  | { kind: "side"; side: Side };

export type DropOp =
  | { op: "plan"; on: string }
  | { op: "backlog" }
  | { op: "release" }
  | { op: "assign"; assignee: string | null }
  | { op: "project"; slug: string }
  | { op: "approve" }
  | { op: "complete" }
  | {
      op: "status";
      status: Exclude<BoardStatus, "done">;
      label: string;
    }
  | { op: "side"; side: Side };

type Reason =
  | {
      key:
        | "taskDrag.approveFirst"
        | "taskDrag.reopenFirst"
        | "taskDrag.reviewFirst"
        | "taskDrag.hardNeedsPerson"
        | "taskDrag.bigNeedsPerson";
    }
  | { key: "taskDrag.heldBy"; values: { handle: string } };

/** What a drop would do: an operation, a refusal with its reason, or `null` when nothing would change (the target stays dark). */
export type Verdict = { op: DropOp } | { refused: Reason } | null;

const refuse = (refused: Reason): Verdict => ({ refused });

/** The server's own reasons, said before the drop instead of after it. */
function closedReason(task: DragTask): Verdict | undefined {
  if (task.status === "draft") return refuse({ key: "taskDrag.approveFirst" });
  if (task.status === "done") return refuse({ key: "taskDrag.reopenFirst" });
  if (task.status === "review") return refuse({ key: "taskDrag.reviewFirst" });
}

/** Pinnwand, `task.release` and `task.claim` take work in these states. */
const pinnable = ["todo", "backlog", "doing"];

export function dropVerdict(
  task: DragTask,
  target: TaskDrop,
  who: { handle: string; today: string },
): Verdict {
  if (task.status === "trash") return null;
  switch (target.kind) {
    case "today": {
      // todo.plan: not for drafts, closed work or work awaiting approval.
      const closed = closedReason(task);
      if (closed) return closed;
      const mine = task.assignee === who.handle;
      if (
        mine &&
        task.status !== "backlog" &&
        (task.plannedOn ?? who.today) === who.today
      )
        return null;
      // todo.plan keeps the assignee: it would land on their day, not mine.
      if (task.assignee && !mine)
        return refuse({
          key: "taskDrag.heldBy",
          values: { handle: task.assignee },
        });
      return { op: { op: "plan", on: who.today } };
    }
    case "backlog":
      if (task.status === "backlog") return null;
      if (task.status === "draft")
        return refuse({ key: "taskDrag.approveFirst" });
      if (task.status === "done")
        return refuse({ key: "taskDrag.reopenFirst" });
      return { op: { op: "backlog" } };
    case "pinboard":
      if (!task.assignee && pinnable.includes(task.status)) return null;
      if (!pinnable.includes(task.status)) return closedReason(task) ?? null;
      return task.assignee === who.handle
        ? { op: { op: "release" } }
        : { op: { op: "assign", assignee: null } };
    case "project":
      if (task.project === target.slug) return null;
      return { op: { op: "project", slug: target.slug } };
    case "person":
      if (task.assignee === target.handle) return null;
      // checkAssignee: hard work needs a person.
      if (target.agent && task.weight === "hard")
        return refuse({ key: "taskDrag.hardNeedsPerson" });
      // task.assign: big work on the pinboard is claimed by a person.
      if (
        target.agent &&
        task.weight === "big" &&
        !task.assignee &&
        pinnable.includes(task.status)
      )
        return refuse({ key: "taskDrag.bigNeedsPerson" });
      return { op: { op: "assign", assignee: target.handle } };
    case "status":
      // The board's rules: a draft is approved by moving it into work.
      if (task.status === target.status) return null;
      if (task.status === "draft")
        return target.status === "done" || target.status === "review"
          ? refuse({ key: "taskDrag.approveFirst" })
          : { op: { op: "approve" } };
      if (target.status === "done") return { op: { op: "complete" } };
      return {
        op: { op: "status", status: target.status, label: target.label },
      };
    case "side":
      if ((task.side ?? "produkt") === target.side) return null;
      return { op: { op: "side", side: target.side } };
  }
}

const TASK = Symbol("task");
const TARGET = Symbol("task-drop");
const LANDS = Symbol("lands");
type Data = Record<string | symbol, unknown>;

export const taskDragData = (task: DragTask): Data => ({ [TASK]: task });
const taskOf = (data: Data) => data[TASK] as DragTask | undefined;
export const isTaskDrag = (data: Data) => TASK in data;

/** A target's data. `closed` is a page's own refusal (see `useTaskDrop`). */
export const targetData = (drop: TaskDrop, closed = false): Data => ({
  [TARGET]: closed ? null : drop,
});

/**
 * What a drop writes: the innermost target's operation, or nothing when the
 * drag was cancelled (Escape, a drop outside every target) or refused.
 */
export function landing(
  source: Data,
  targets: { data: Data }[],
  who: { handle: string; today: string },
): DropOp | null {
  const task = taskOf(source);
  const drop = targets[0]?.data[TARGET] as TaskDrop | null | undefined;
  if (!task || !drop) return null;
  const verdict = dropVerdict(task, drop, who);
  return verdict && "op" in verdict ? verdict.op : null;
}

type DropActions = Pick<
  TaskActions,
  | "plan"
  | "toBacklog"
  | "release"
  | "assign"
  | "update"
  | "approve"
  | "complete"
  | "setStatus"
>;
type Translate = ReturnType<typeof useT>;

/** Each operation is the action the row menu and the pickers already run. */
export function runDrop(
  actions: DropActions,
  task: DragTask,
  op: DropOp,
  { t, projectName }: { t: Translate; projectName: (slug: string) => string },
): Promise<unknown> {
  switch (op.op) {
    case "plan":
      return actions.plan(task, op.on);
    case "backlog":
      return actions.toBacklog(task);
    case "release":
      return actions.release(task);
    case "assign":
      return actions.assign(task, op.assignee);
    case "project":
      return actions.update(
        task,
        { project: op.slug },
        {
          undoLabel: t("taskDrag.movedToProject", {
            name: projectName(op.slug),
          }),
        },
      );
    case "approve":
      return actions.approve(task);
    case "complete":
      return actions.complete(task);
    case "status":
      return actions.setStatus(
        task,
        op.status,
        t("webViews.movedTo", { column: op.label }),
      );
    case "side":
      return actions.update(
        task,
        { side: op.side },
        {
          undoLabel: t(
            op.side === "sales"
              ? "projectTaskSide.movedSales"
              : "projectTaskSide.movedProduct",
          ),
        },
      );
  }
}

export type RunDrop = (task: DragTask, op: DropOp) => unknown;

/** The default for every target: `runDrop` with this page's actions. */
export function useRunDrop(): RunDrop {
  const actions = useTaskActions();
  const t = useT();
  const projects = useProjects();
  return useCallback(
    (task, op) =>
      runDrop(actions, task, op, {
        t,
        projectName: (slug) => projects.bySlug.get(slug)?.name ?? slug,
      }).catch(() => undefined),
    [actions, t, projects],
  );
}

/** The one place a task drop lands. A drop sound (#111) belongs here. */
function land(run: RunDrop, task: DragTask, op: DropOp) {
  void Promise.resolve(run(task, op)).catch(() => undefined);
}

function useWho() {
  const me = useMe();
  return { handle: me.handle, today: isoDate(new Date()) };
}

// The task being dragged, for targets that show themselves and lists that
// keep its row mounted. One drag at a time.
type Dragging = { task: DragTask; height: number };
let dragging: Dragging | null = null;
let hint: { text: string; refused: boolean; owner: object } | null = null;
const listeners = new Set<() => void>();
const emit = () => {
  for (const listener of listeners) listener();
};
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};

export function useDraggingTask() {
  return useSyncExternalStore(
    subscribe,
    () => dragging,
    () => null,
  );
}

const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
const canScroll = ({ source }: { source: { data: Data } }) =>
  isTaskDrag(source.data);

let mainScroll: { count: number; stop: () => void } | null = null;
/** The page scrolls while a task is held near its top or bottom edge. */
function retainMainScroll() {
  if (!mainScroll) {
    const main = document.getElementById("main");
    mainScroll = {
      count: 0,
      stop: main
        ? autoScrollForElements({ element: main, canScroll })
        : () => {},
    };
  }
  const held = mainScroll;
  held.count++;
  return () => {
    if (--held.count > 0 || mainScroll !== held) return;
    held.stop();
    mainScroll = null;
  };
}

/** A scroll area (board, column, rail tree) that scrolls under a held task. */
export function useDragAutoScroll(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    return autoScrollForElements({ element, canScroll });
  }, [ref]);
}

/** Presses that start a drag: the row's open target, or the card itself. */
function grabbable(element: HTMLElement, x: number, y: number) {
  const control = document
    .elementFromPoint(x, y)
    ?.closest("a, button, input, textarea, select, [contenteditable]");
  return (
    !control ||
    control === element ||
    control.hasAttribute("data-row-open") ||
    !element.contains(control)
  );
}

type Lift = {
  source: HTMLElement;
  image: HTMLElement;
  caption: HTMLElement;
  origin: { clientX: number; clientY: number };
  unsubscribe: () => void;
};
// The copy under the pointer. It lives here, not in a binding: lists rebind
// their rows when they render, and a drag must survive that.
let lift: Lift | null = null;

function follow(x: number, y: number) {
  if (lift)
    lift.image.style.translate = `${x - lift.origin.clientX}px ${y - lift.origin.clientY}px`;
}
// The source's own `drag` events carry the pointer too (Firefox sends 0, 0).
const onNativeDrag = (event: DragEvent) => {
  if (event.clientX || event.clientY) follow(event.clientX, event.clientY);
};

function putDown() {
  if (!lift) return;
  window.removeEventListener("drag", onNativeDrag, true);
  lift.unsubscribe();
  lift.image.remove();
  lift.source.style.opacity = "";
  lift = null;
}

let watching = false;
function watchDrags() {
  if (watching) return;
  watching = true;
  monitorForElements({
    canMonitor: ({ source }) => isTaskDrag(source.data),
    onDrag: ({ location }) =>
      follow(location.current.input.clientX, location.current.input.clientY),
    onDrop: ({ location }) => {
      dragging = null;
      hint = null;
      emit();
      const landed = Boolean(location.current.dropTargets[0]?.data[LANDS]);
      const current = lift;
      if (!current || reduced()) return putDown();
      current.caption.remove();
      // Landed: the copy sinks into the target. Not: it flies back.
      const animation = current.image.animate(
        landed
          ? [{ opacity: 1 }, { opacity: 0, scale: "0.92" }]
          : [{}, { translate: "0px 0px", rotate: "0deg" }],
        { duration: landed ? 140 : 200, easing: "ease-out", fill: "forwards" },
      );
      animation.onfinish = putDown;
      animation.oncancel = putDown;
    },
  });
}

/** A wide row is held as a compact card. */
const HELD_WIDTH = 320;

function liftCopy(
  source: HTMLElement,
  origin: { clientX: number; clientY: number },
) {
  putDown();
  const rect = source.getBoundingClientRect();
  const width = Math.min(rect.width, HELD_WIDTH);
  const image = document.createElement("div");
  const copy = source.cloneNode(true) as HTMLElement;
  copy.removeAttribute("data-task");
  copy.removeAttribute("data-board-card");
  for (const child of copy.querySelectorAll("[id]"))
    child.removeAttribute("id");
  copy.classList.add("glass-sheet");
  Object.assign(copy.style, {
    width: `${width}px`,
    height: `${rect.height}px`,
    opacity: "1",
    boxShadow: "0 18px 40px rgb(0 0 12 / 0.45)",
  });
  const caption = document.createElement("div");
  caption.className =
    "glass-sheet mt-2 ml-3 w-fit max-w-[min(360px,90vw)] rounded-full px-3 py-1 text-[12.5px] font-medium text-text empty:hidden data-refused:text-bernstein";
  image.append(copy, caption);
  image.inert = true;
  image.setAttribute("aria-hidden", "true");
  image.setAttribute("data-task-drag-image", "");
  // It hangs below-right of the pointer: the target under it stays visible.
  Object.assign(image.style, {
    position: "fixed",
    pointerEvents: "none",
    zIndex: "60",
    left: `${Math.max(8, Math.min(origin.clientX + 14, innerWidth - width - 8))}px`,
    top: `${origin.clientY + 10}px`,
    rotate: reduced() ? "" : "-1.2deg",
  });
  document.body.append(image);
  const show = () => {
    caption.textContent = hint?.text ?? "";
    caption.toggleAttribute("data-refused", Boolean(hint?.refused));
  };
  show();
  lift = { source, image, caption, origin, unsubscribe: subscribe(show) };
  window.addEventListener("drag", onNativeDrag, true);
}

/**
 * Makes `element` a drag source for `task`. A copy of the card follows the
 * pointer and names what the target under it will do; the original stays
 * faint in place (or hidden, `hideSource`, where the page shows a gap). A
 * drop that writes nothing sends the copy back to where it came from.
 */
export function bindTaskDrag(
  element: HTMLElement,
  task: DragTask,
  { hideSource = false }: { hideSource?: boolean } = {},
) {
  watchDrags();
  const release = retainMainScroll();
  const stop = draggable({
    element,
    canDrag: ({ input }) => grabbable(element, input.clientX, input.clientY),
    getInitialData: () => taskDragData(task),
    onGenerateDragPreview: ({ nativeSetDragImage, location }) => {
      disableNativeDragPreview({ nativeSetDragImage });
      liftCopy(
        element.querySelector<HTMLElement>("[data-task]") ?? element,
        location.initial.input,
      );
    },
    onDragStart: () => {
      if (!lift) return;
      lift.source.style.opacity = hideSource ? "0" : "0.35";
      dragging = { task, height: lift.source.getBoundingClientRect().height };
      emit();
    },
  });
  return () => {
    stop();
    release();
  };
}

/**
 * The keyboard's way to a target (Shift+← → on the board): the same rules
 * and the same landing as a drop; a refusal says why in a toast.
 */
export function useDropByKey() {
  const t = useT();
  const who = useWho();
  const runDefault = useRunDrop();
  return (task: DragTask, target: TaskDrop, run: RunDrop = runDefault) => {
    const verdict = dropVerdict(task, target, who);
    if (verdict && "refused" in verdict) toast(reasonText(t, verdict.refused));
    else if (verdict) land(run, task, verdict.op);
  };
}

export type DropPhase = "idle" | "ready" | "over" | "refused";

/** The look of a target, the same everywhere: faint when it can take the held task, lit under it, amber when it refuses. */
export const dropClass: Record<DropPhase, string> = {
  idle: "",
  ready: "shadow-[inset_0_0_0_1px_rgb(111_157_255/0.4)]",
  over: "bg-strom/18 shadow-[inset_0_0_0_1.5px_rgb(111_157_255/0.75)]",
  refused: "bg-bernstein/10 shadow-[inset_0_0_0_1.5px_rgb(255_190_92/0.6)]",
};

const reasonText = (t: Translate, reason: Reason) =>
  reason.key === "taskDrag.heldBy"
    ? t(reason.key, reason.values)
    : t(reason.key);

/** The text under the held task while it is over a target. */
function hintText(t: Translate, target: TaskDrop, verdict: Verdict) {
  if (!verdict) return null;
  if ("refused" in verdict) return reasonText(t, verdict.refused);
  switch (target.kind) {
    case "today":
      return t("taskDrag.planToday");
    case "backlog":
      return t("webTasks.toBacklog");
    case "pinboard":
      return t("webTasks.backToPinboard");
    case "person":
      return t("taskDrag.assignTo", { name: target.name });
    case "project":
      return t("taskDrag.moveTo", { name: target.name });
    case "status":
      return t("taskDrag.moveTo", { name: target.label });
    case "side":
      return null;
  }
}

/**
 * Makes an element a drop target for tasks. `accepts` adds a page's own
 * rule (a product's sides take only its own tasks); `run` replaces the
 * default `runDrop` where the page keeps its own state around the write.
 */
export function useTaskDrop<E extends HTMLElement = HTMLElement>(
  target: TaskDrop | null,
  {
    run,
    accepts,
  }: { run?: RunDrop; accepts?: (task: DragTask) => boolean } = {},
) {
  const t = useT();
  const who = useWho();
  const runDefault = useRunDrop();
  const [element, setElement] = useState<E | null>(null);
  const [over, setOver] = useState(false);
  const held = useDraggingTask();
  const latest = useRef({ target, who, run: run ?? runDefault, accepts, t });
  useLayoutEffect(() => {
    latest.current = { target, who, run: run ?? runDefault, accepts, t };
  });
  const key = target && JSON.stringify(target);
  useEffect(() => {
    if (!element || !key) return;
    const owner = {};
    const verdictOf = (data: Data) => {
      const { target, who, accepts } = latest.current;
      const task = taskOf(data);
      if (!task || !target || (accepts && !accepts(task))) return null;
      return dropVerdict(task, target, who);
    };
    const show = (data: Data, inner: boolean) => {
      setOver(inner);
      const { target, t } = latest.current;
      if (inner && target) {
        const verdict = verdictOf(data);
        const text = hintText(t, target, verdict);
        hint = text
          ? { text, refused: Boolean(verdict && "refused" in verdict), owner }
          : null;
        emit();
      } else if (hint?.owner === owner) {
        hint = null;
        emit();
      }
    };
    return dropTargetForElements({
      element,
      canDrop: ({ source }) => verdictOf(source.data) !== null,
      getData: ({ source }) => {
        const verdict = verdictOf(source.data);
        const data = targetData(
          latest.current.target as TaskDrop,
          !verdict || "refused" in verdict,
        );
        data[LANDS] = Boolean(verdict && "op" in verdict);
        return data;
      },
      onDropTargetChange: ({ source, location, self }) =>
        show(
          source.data,
          location.current.dropTargets[0]?.element === self.element,
        ),
      onDragLeave: ({ source }) => show(source.data, false),
      onDrop: ({ source, location, self }) => {
        show(source.data, false);
        if (location.current.dropTargets[0]?.element !== self.element) return;
        // A refusal takes the drop only to say why again; nothing is written.
        const verdict = verdictOf(source.data);
        if (verdict && "refused" in verdict)
          toast(reasonText(latest.current.t, verdict.refused));
        const task = taskOf(source.data);
        const op = landing(
          source.data,
          location.current.dropTargets,
          latest.current.who,
        );
        if (task && op) land(latest.current.run, task, op);
      },
    });
  }, [element, key]);

  const verdict =
    held && target && (!accepts || accepts(held.task))
      ? dropVerdict(held.task, target, who)
      : null;
  const phase: DropPhase = !verdict
    ? "idle"
    : "refused" in verdict
      ? over
        ? "refused"
        : "idle"
      : over
        ? "over"
        : "ready";
  return { ref: setElement, phase, over: phase === "over" };
}
