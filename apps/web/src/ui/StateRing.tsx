import type { CSSProperties } from "react";
import { cx } from "./cx";
import { IconAgent, IconCheck } from "./icons";

export type RingState =
  | "open"
  | "doing"
  | "blocked"
  | "agent"
  | "review"
  | "draft"
  | "done";

/**
 * The ring carries a task's state: empty (open), a lamp (in progress, breathing
 * while an agent is on it), a pause (blocked), a Glut dot (waits for
 * approval), dashed (draft), filled (done). Styles live in styles.css, and in
 * classic/classic.css, where the agent itself stands in the ring.
 */
export function StateRing({
  state,
  size,
  className,
}: {
  state: RingState;
  size?: number;
  className?: string;
}) {
  return (
    <span
      aria-hidden="true"
      className={cx("state-ring", className)}
      data-state={state}
      style={size ? ({ "--ring": `${size}px` } as CSSProperties) : undefined}
    >
      {state === "done" || state === "open" ? (
        <IconCheck strokeWidth={2.4} />
      ) : state === "agent" ? (
        <IconAgent className="glass:hidden" />
      ) : null}
    </span>
  );
}

/** Maps a task to its ring. */
export function ringState(task: {
  status: string;
  blocker?: string | null;
  /** Open tasks a link says this one waits for. */
  blockedBy?: number[];
  assigneeKind?: string | null;
}): RingState {
  if (task.status === "done") return "done";
  if (task.status === "draft") return "draft";
  if (task.blocker || task.blockedBy?.length) return "blocked";
  if (task.status === "review") return "review";
  if (task.status === "doing")
    return task.assigneeKind === "agent" ? "agent" : "doing";
  return "open";
}
