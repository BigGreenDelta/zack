import type { CSSProperties } from "react";
import { useT } from "../i18n";
import { cx } from "./cx";
import { IconAgent } from "./icons";

export type AvatarActor = {
  handle: string;
  name: string;
  kind: "human" | "agent";
  color?: string | null;
};

const sizes = {
  xs: "size-5 text-[10px]",
  sm: "size-[26px] text-[11px]",
  md: "size-[30px] text-[12px]",
  lg: "size-[38px] text-[14px]",
} as const;

/** A stable hue per handle, for Classic, where the actor has no colour. */
function tint(handle: string) {
  let hash = 2166136261;
  for (const char of handle)
    hash = Math.imul(hash ^ char.charCodeAt(0), 16777619) >>> 0;
  return `hsl(${hash % 360} 42% 40%)`;
}

/**
 * People are a disc with an initial, agents a rounded tile with the robot.
 * Both stay neutral, so colour is left to what needs you. The current user is
 * the filled one. In Classic people wear their colour, you a thin ring.
 */
export function Avatar({
  actor,
  size = "sm",
  me = false,
  className,
}: {
  actor: AvatarActor;
  size?: keyof typeof sizes;
  me?: boolean;
  className?: string;
}) {
  const t = useT();
  const agent = actor.kind === "agent";
  const label = agent ? t("webUi.agentName", { name: actor.name }) : actor.name;
  return (
    <span
      role="img"
      aria-label={label}
      title={agent ? t("webUi.agentTitle", { name: actor.name }) : actor.name}
      className={cx(
        "relative inline-flex shrink-0 items-center justify-center font-semibold tracking-[0.02em] select-none",
        sizes[size],
        agent
          ? "rounded-[32%] bg-fill-2 text-text shadow-[inset_0_0_0_1px_var(--color-line)]"
          : cx(
              "rounded-full classic:bg-[color-mix(in_oklab,var(--c)_82%,#000)] classic:text-white",
              me
                ? "glass:bg-contrast glass:text-bg classic:shadow-[0_0_0_1.5px_var(--color-bg),0_0_0_2.5px_var(--color-text-3)]"
                : "glass:bg-fill-3 glass:text-text",
            ),
        className,
      )}
      style={
        agent
          ? undefined
          : ({ "--c": actor.color ?? tint(actor.handle) } as CSSProperties)
      }
    >
      {agent ? (
        <IconAgent className="relative size-[52%]" />
      ) : (
        <span aria-hidden="true" className="relative leading-none">
          {(actor.name || actor.handle).charAt(0).toUpperCase()}
        </span>
      )}
    </span>
  );
}

/** Actor name; an agent's is set in mono. */
export function ActorName({
  actor,
  className,
}: {
  actor: Pick<AvatarActor, "name" | "kind" | "handle">;
  className?: string;
}) {
  return (
    <span className={cx("inline-flex items-center gap-1", className)}>
      <span
        className={
          actor.kind === "agent" ? "font-mono text-[0.9em]" : undefined
        }
      >
        {actor.kind === "agent" ? actor.handle : actor.name}
      </span>
    </span>
  );
}
