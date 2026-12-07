import { cx } from "./cx";
import { IconSpark } from "./icons";
import { useMetalMotion } from "./metal-budget";

export type AvatarActor = {
  handle: string;
  name: string;
  kind: "human" | "agent";
  color?: string | null;
};

const sizes = {
  xs: "size-5 text-[10px]",
  sm: "size-6 text-[11px]",
  md: "size-7 text-[12px]",
  lg: "size-9 text-[14px]",
} as const;

/** A muted, stable tint per handle, used when the actor has no color. */
function tint(handle: string) {
  let hash = 2166136261;
  for (const char of handle)
    hash = Math.imul(hash ^ char.charCodeAt(0), 16777619) >>> 0;
  return `hsl(${hash % 360} 22% 30%)`;
}

/**
 * Humans are circles with their initial. Agents are rounded squares with the
 * spark glyph, never styled like a person. The current user gets a gold ring.
 */
export function Avatar({
  actor,
  size = "sm",
  me = false,
  animateRing = false,
  className,
}: {
  actor: AvatarActor;
  size?: keyof typeof sizes;
  me?: boolean;
  /** Ask for a slowly turning gold ring (subject to the metal budget). */
  animateRing?: boolean;
  className?: string;
}) {
  const motion = useMetalMotion(me && animateRing);
  const agent = actor.kind === "agent";
  const label = agent ? `Agent ${actor.name}` : actor.name;
  return (
    <span
      role="img"
      aria-label={label}
      title={agent ? `${actor.name} (Agent)` : actor.name}
      className={cx(
        "relative inline-flex shrink-0 items-center justify-center font-medium text-text select-none",
        agent ? "rounded-[30%]" : "rounded-full",
        sizes[size],
        me && "metal-ring",
        className,
      )}
      data-metal={me ? "gold" : undefined}
      data-animated={motion.animate && !motion.paused ? "" : undefined}
      style={me ? { ["--ring-width" as string]: "1.5px" } : undefined}
    >
      <span
        aria-hidden="true"
        className={cx(
          "absolute inset-0",
          agent
            ? "rounded-[30%] border border-line-strong bg-[linear-gradient(160deg,#2a2f37,#15181e)]"
            : "rounded-full",
        )}
        style={
          agent ? undefined : { background: actor.color ?? tint(actor.handle) }
        }
      />
      {agent ? (
        <IconSpark className="relative size-[55%] text-chrome" />
      ) : (
        <span aria-hidden="true" className="relative leading-none">
          {(actor.name || actor.handle).charAt(0).toUpperCase()}
        </span>
      )}
    </span>
  );
}

/** Actor name with the spark glyph for agents. */
export function ActorName({
  actor,
  className,
}: {
  actor: Pick<AvatarActor, "name" | "kind" | "handle">;
  className?: string;
}) {
  return (
    <span className={cx("inline-flex items-center gap-1", className)}>
      {actor.kind === "agent" && (
        <IconSpark size={11} className="shrink-0 text-chrome" />
      )}
      <span
        className={
          actor.kind === "agent" ? "font-mono text-[0.92em]" : undefined
        }
      >
        {actor.kind === "agent" ? actor.handle : actor.name}
      </span>
    </span>
  );
}
