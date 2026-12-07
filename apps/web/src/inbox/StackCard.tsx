import {
  animate,
  type MotionValue,
  motion,
  useMotionValue,
  useTransform,
} from "motion/react";
import { type ReactNode, useEffect, useRef } from "react";
import { cx } from "../ui/cx";
import { useMetalRing } from "../ui/Metal";
import type { Direction, DirectionLabel } from "./model";

export type Velocity = { x: number; y: number };
export type Leave = { dir: Direction; velocity: Velocity };

/** The release spring when a swipe does not commit: fast, a touch of bounce. */
const snapBack = { type: "spring", duration: 0.4, bounce: 0.2 } as const;
/** How the cards behind settle into place: no bounce. */
const settle = { type: "spring", duration: 0.45, bounce: 0 } as const;
/** Distance that commits a swipe without a flick. */
const COMMIT_X = 120;
const COMMIT_Y = 100;
/** A flick commits from this speed (px/s) after a short distance. */
const FLICK = 600;

const stampPlace: Record<Direction, string> = {
  // On the trailing edge, which stays on screen while the card moves.
  accept: "top-[45%] left-6 -rotate-6",
  later: "top-[45%] right-6 rotate-6",
  pass: "inset-x-0 top-[38%] mx-auto w-fit",
  drop: "inset-x-0 top-[52%] mx-auto w-fit",
};

function Stamp({
  dir,
  label,
  opacity,
}: {
  dir: Direction;
  label: string;
  opacity: MotionValue<number>;
}) {
  return (
    <motion.span
      aria-hidden="true"
      style={{ opacity }}
      className={cx(
        "glass pointer-events-none absolute z-20 rounded-full px-3 py-1 text-meta font-medium",
        dir === "drop" ? "text-danger" : "text-text",
        stampPlace[dir],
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
  first,
  onSwipe,
  onTap,
  onGone,
  children,
}: {
  depth: number;
  leave: Leave | null;
  interactive: boolean;
  draft: boolean;
  labels: Record<Direction, DirectionLabel>;
  reduced: boolean;
  /** Rendered with the page: no entrance. */
  first: boolean;
  onSwipe: (dir: Direction, velocity: Velocity) => void;
  onTap: () => void;
  onGone: () => void;
  children: ReactNode;
}) {
  const x = useMotionValue(0);
  const y = useMotionValue(0);
  const opacity = useMotionValue(1);
  const rotate = useTransform(x, [-480, 480], reduced ? [0, 0] : [-9, 9]);
  const stamps = {
    accept: useTransform(x, [24, COMMIT_X], [0, 1]),
    later: useTransform(x, [-24, -COMMIT_X], [0, 1]),
    pass: useTransform(y, [-24, -COMMIT_Y], [0, 1]),
    drop: useTransform(y, [24, COMMIT_Y], [0, 1]),
  };
  // The active card's chrome edge; drafts keep their dashed outline instead.
  const metal = depth === 0 && !draft;
  const ring = useMetalRing({ kind: "chrome", animate: metal && !leave });
  const drag = useRef<{
    id: number;
    sx: number;
    sy: number;
    moved: boolean;
  } | null>(null);
  const latest = useRef({ onGone, labels });
  latest.current = { onGone, labels };

  useEffect(() => {
    if (!leave) {
      const back = [
        animate(x, 0, snapBack),
        animate(y, 0, snapBack),
        animate(opacity, 1, { duration: 0.15 }),
      ];
      return () => {
        for (const control of back) control.stop();
      };
    }
    const { dir, velocity } = leave;
    const far = { x: window.innerWidth, y: window.innerHeight };
    const target = {
      x:
        dir === "accept"
          ? far.x
          : dir === "later"
            ? -far.x
            : x.get() + velocity.x * 0.2,
      y:
        dir === "pass"
          ? -far.y
          : dir === "drop"
            ? far.y
            : y.get() + velocity.y * 0.2,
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
    });
    fade.then(() => latest.current.onGone());
    controls.push(fade);
    return () => {
      for (const control of controls) control.stop();
    };
  }, [leave, opacity, reduced, x, y]);

  const enabled = (dir: Direction) => !!latest.current.labels[dir];

  const release = (pointerId: number) => {
    const state = drag.current;
    if (!state || state.id !== pointerId) return;
    drag.current = null;
    if (!state.moved) {
      onTap();
      return;
    }
    const ox = x.get();
    const oy = y.get();
    const velocity = { x: x.getVelocity(), y: y.getVelocity() };
    const horizontal = Math.abs(ox) > Math.abs(oy);
    const dir: Direction = horizontal
      ? ox > 0
        ? "accept"
        : "later"
      : oy < 0
        ? "pass"
        : "drop";
    const distance = Math.abs(horizontal ? ox : oy);
    const speed = horizontal ? velocity.x : velocity.y;
    const flick =
      Math.sign(speed) === Math.sign(horizontal ? ox : oy) &&
      Math.abs(speed) > FLICK &&
      distance > 24;
    if (
      enabled(dir) &&
      (distance > (horizontal ? COMMIT_X : COMMIT_Y) || flick)
    )
      onSwipe(dir, velocity);
    else {
      animate(x, 0, { ...snapBack, velocity: velocity.x });
      animate(y, 0, { ...snapBack, velocity: velocity.y });
    }
  };

  return (
    <motion.div
      className="absolute inset-x-0 top-0 h-full origin-bottom"
      style={{ zIndex: leave ? 30 : 20 - depth * 10 }}
      initial={first || reduced ? false : { scale: 0.87, y: 42, opacity: 0 }}
      animate={{
        scale: 1 - depth * 0.045,
        y: depth * 14,
        opacity: depth > 1 ? 0.55 : 1,
      }}
      transition={reduced ? { duration: 0 } : settle}
    >
      <motion.div
        style={{ x, y, rotate, opacity, ...(metal ? ring.props.style : {}) }}
        aria-hidden={depth > 0 || !!leave || undefined}
        inert={depth > 0 || !!leave || undefined}
        onPointerDown={(event) => {
          if (!interactive || event.button !== 0) return;
          if ((event.target as Element).closest("button, a, input")) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          x.stop();
          y.stop();
          drag.current = {
            id: event.pointerId,
            sx: event.clientX - x.get(),
            sy: event.clientY - y.get(),
            moved: false,
          };
        }}
        onPointerMove={(event) => {
          const state = drag.current;
          if (!state || state.id !== event.pointerId) return;
          let dx = event.clientX - state.sx;
          let dy = event.clientY - state.sy;
          if (!state.moved && Math.hypot(dx, dy) > 6) state.moved = true;
          // Directions that do nothing on this card give way, but only a little.
          if (!enabled(dx > 0 ? "accept" : "later")) dx *= 0.2;
          if (!enabled(dy < 0 ? "pass" : "drop")) dy *= 0.2;
          x.set(dx);
          y.set(dy);
        }}
        onPointerUp={(event) => release(event.pointerId)}
        onPointerCancel={() => {
          drag.current = null;
          animate(x, 0, snapBack);
          animate(y, 0, snapBack);
        }}
        data-metal={metal ? ring.props["data-metal"] : undefined}
        data-animated={metal ? ring.props["data-animated"] : undefined}
        className={cx(
          "relative h-full touch-none rounded-card bg-surface shadow-float select-none",
          metal && ring.className,
          draft
            ? "border border-dashed border-text-3/55"
            : depth > 0 && "border border-line-strong",
          interactive && "cursor-grab active:cursor-grabbing",
        )}
      >
        {depth === 0 &&
          !leave &&
          (Object.keys(stamps) as Direction[]).map((dir) => {
            const label = labels[dir];
            return label ? (
              <Stamp
                key={dir}
                dir={dir}
                label={label.label}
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
