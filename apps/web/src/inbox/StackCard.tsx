import {
  animate,
  type MotionValue,
  motion,
  useMotionValue,
  useTransform,
} from "motion/react";
import { type ReactNode, useEffect, useLayoutEffect, useRef } from "react";
import { cx } from "../ui/cx";
import {
  COMMIT_X,
  type Swipe,
  snapBack,
  useInboxSwipe,
  type Velocity,
} from "./useInboxSwipe";

export type Leave = { dir: Swipe; velocity: Velocity };

/** How the cards behind settle into place: no bounce. */
const settle = { type: "spring", duration: 0.45, bounce: 0 } as const;

const stampPlace: Record<Swipe, string> = {
  // On the trailing edge, which stays on screen while the card moves.
  right: "top-6 left-5 -rotate-[7deg]",
  left: "top-6 right-5 rotate-[7deg]",
};
/** The light of a stamp: affirmative Minze, destructive Glut, the rest Silber. */
const stampTone = {
  primary: "bg-minze text-[#06231a]",
  plain: "bg-silber text-[#0a0f24]",
  danger: "bg-glut text-[#2a0b03]",
};
export type StampLabel = {
  label: string;
  tone: keyof typeof stampTone;
  skip?: boolean;
};

function Stamp({
  dir,
  label,
  tone,
  opacity,
}: {
  dir: Swipe;
  label: string;
  tone: keyof typeof stampTone;
  opacity: MotionValue<number>;
}) {
  // It presses in as it lights: full size exactly where letting go decides.
  const scale = useTransform(opacity, [0, 1], [0.86, 1]);
  return (
    <motion.span
      aria-hidden="true"
      style={{ opacity, scale }}
      className={cx(
        "pointer-events-none absolute z-20 max-w-[calc(100%-2.5rem)] truncate rounded-control px-3.5 py-[7px] text-[17px] leading-none font-bold shadow-[0_8px_20px_-8px_rgb(0_0_10/0.7)]",
        stampPlace[dir],
        stampTone[tone],
      )}
    >
      {label}
    </motion.span>
  );
}

/**
 * One card of the stack. The top card follows the pointer 1:1 (motion values,
 * no re-render per move), commits on distance or velocity, and otherwise
 * springs back. A leaving card flies out with its release velocity; taking
 * the leave away mid-flight (undo) springs it back from where it is.
 */
export function StackCard({
  depth,
  leave,
  interactive,
  draft,
  labels,
  reduced,
  settling,
  onSwipe,
  onTap,
  onGone,
  children,
}: {
  depth: number;
  leave: Leave | null;
  interactive: boolean;
  draft: boolean;
  /** What each side does, or null when it does nothing on this card. */
  labels: Record<Swipe, StampLabel | null>;
  reduced: boolean;
  /** A swipe is in flight: the cards behind move up smoothly. */
  settling: boolean;
  /** Returns true when the card leaves; false springs it back (an armed option, a step). */
  onSwipe: (dir: Swipe, velocity: Velocity) => boolean;
  onTap: () => void;
  onGone: () => void;
  children: ReactNode;
}) {
  const x = useMotionValue(0);
  const y = useMotionValue(0);
  const opacity = useMotionValue(1);
  // Held by its upper half it tilts with the hand, by its lower half against
  // it, as a card on a table does.
  const grab = useMotionValue(1);
  const rotate = useTransform<number, number>(
    [x, grab],
    ([dx = 0, side = 1]) =>
      reduced ? 0 : Math.max(-12, Math.min(12, (dx / 480) * 9 * side)),
  );
  const stamps = {
    right: useTransform(x, [24, COMMIT_X], [0, 1]),
    left: useTransform(x, [-24, -COMMIT_X], [0, 1]),
  };
  const latest = useRef({ onGone, labels });
  latest.current = { onGone, labels };
  // The top card sizes the pile; once it leaves it keeps the height it had,
  // so it flies out whole while the next one takes its place.
  const frame = useRef<HTMLDivElement | null>(null);
  const height = useRef<number | null>(null);
  const top = depth === 0 && !leave;
  useLayoutEffect(() => {
    if (top && frame.current) height.current = frame.current.offsetHeight;
  });

  useEffect(() => {
    if (!leave) {
      const home = reduced ? { duration: 0 } : snapBack;
      const back = [
        animate(x, 0, home),
        animate(y, 0, home),
        animate(opacity, 1, { duration: 0.15 }),
      ];
      return () => {
        for (const control of back) control.stop();
      };
    }
    const { dir, velocity } = leave;
    const far = { x: window.innerWidth };
    const target = {
      x: dir === "right" ? far.x : -far.x,
      y: y.get() + velocity.y * 0.1,
    };
    const fly = { type: "spring", duration: 0.5, bounce: 0 } as const;
    const controls = reduced
      ? []
      : [
          animate(x, target.x, { ...fly, velocity: velocity.x }),
          animate(y, target.y, { ...fly, velocity: velocity.y }),
        ];
    const fade = animate(opacity, 0, {
      duration: reduced ? 0.15 : 0.28,
      ease: "linear",
      onComplete: () => latest.current.onGone(),
    });
    controls.push(fade);
    return () => {
      for (const control of controls) control.stop();
    };
  }, [leave, opacity, reduced, x, y]);

  const { onPointerDown, ...swipe } = useInboxSwipe({
    x,
    y,
    grab,
    reduced,
    enabled: (dir) => !!latest.current.labels[dir],
    onSwipe,
    onTap,
  });

  return (
    <motion.div
      ref={frame}
      className={cx(
        "origin-bottom",
        top
          ? "relative flex min-h-[300px] flex-col"
          : "absolute inset-x-0 top-0 h-full",
        // A card that is leaving must not catch the next press.
        !interactive && "pointer-events-none",
      )}
      style={{
        zIndex: leave ? 30 : 20 - depth * 10,
        height: leave && height.current ? height.current : undefined,
      }}
      initial={false}
      animate={{
        scale: 1 - depth * 0.055,
        y: depth * 20,
        opacity: depth > 1 ? 0.7 : 1,
      }}
      // Only a hand's swipe settles the cards behind; a key or a tap is instant.
      transition={reduced || !settling ? { duration: 0 } : settle}
    >
      <motion.div
        style={{ x, y, rotate, opacity }}
        aria-hidden={depth > 0 || !!leave || undefined}
        inert={depth > 0 || !!leave || undefined}
        {...swipe}
        onPointerDown={(event) => {
          if (
            !interactive ||
            (event.target as Element).closest(
              "button, a, input, textarea, select, label, [data-portfolio-review]",
            )
          )
            return;
          onPointerDown(event);
        }}
        className={cx(
          // No backdrop blur: the card moves under the finger every frame.
          "rim relative h-full flex-1 touch-pan-y touch-pinch-zoom overflow-hidden rounded-stack [background:var(--card-face)] shadow-[var(--card-shadow)] select-none",
          // A draft is not real yet: a dashed line runs inside its edge.
          draft &&
            "after:pointer-events-none after:absolute after:inset-[7px] after:rounded-[20px] after:border-[1.2px] after:border-dashed after:border-contrast/40",
          interactive && "cursor-grab active:cursor-grabbing",
        )}
      >
        <span
          aria-hidden="true"
          className={cx(
            "pointer-events-none absolute inset-0 bg-ink transition-opacity duration-300 motion-reduce:duration-150",
            depth === 0
              ? "opacity-0"
              : depth === 1
                ? "opacity-20"
                : "opacity-[0.38]",
          )}
        />
        {depth === 0 &&
          !leave &&
          (Object.keys(stamps) as Swipe[]).map((dir) => {
            const label = labels[dir];
            return label ? (
              <Stamp
                key={dir}
                dir={dir}
                label={label.label}
                tone={label.tone}
                opacity={stamps[dir]}
              />
            ) : null;
          })}
        <div
          className={cx(
            "h-full transition-opacity duration-150",
            depth > 0 && "opacity-0",
          )}
        >
          {children}
        </div>
      </motion.div>
    </motion.div>
  );
}
