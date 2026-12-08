import {
  animate,
  type MotionValue,
  motion,
  useMotionValue,
  useTransform,
} from "motion/react";
import { type ReactNode, useEffect, useRef } from "react";
import { cx } from "../ui/cx";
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
  accept: "top-6 left-5 -rotate-[7deg] bg-minze text-[#06231a]",
  later: "top-6 right-5 rotate-[7deg] bg-silber text-[#0a0f24]",
  pass: "inset-x-0 top-[30%] mx-auto w-fit bg-strom text-[#061233]",
  drop: "inset-x-0 top-[42%] mx-auto w-fit bg-glut text-[#2a0b03]",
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
        "pointer-events-none absolute z-20 rounded-control px-3.5 py-[7px] text-[17px] leading-none font-bold shadow-[0_8px_20px_-8px_rgb(0_0_10/0.7)]",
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
        scale: 1 - depth * 0.055,
        y: depth * 20,
        opacity: depth > 1 ? 0.7 : 1,
      }}
      transition={reduced ? { duration: 0 } : settle}
    >
      <motion.div
        style={{ x, y, rotate, opacity }}
        aria-hidden={depth > 0 || !!leave || undefined}
        inert={depth > 0 || !!leave || undefined}
        onPointerDown={(event) => {
          if (!interactive || event.button !== 0) return;
          if (
            (event.target as Element).closest(
              "button, a, input, [data-portfolio-review]",
            )
          )
            return;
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
        className={cx(
          // No backdrop blur: the card moves under the finger every frame.
          "rim relative h-full touch-none overflow-hidden rounded-stack bg-[linear-gradient(180deg,rgb(33_38_66/0.97),rgb(16_19_35/0.98))] shadow-[0_30px_60px_-20px_rgb(0_0_10/0.85),0_4px_12px_rgb(0_0_10/0.3)] transition-[filter] duration-300 select-none",
          depth === 1 && "brightness-[0.8]",
          depth > 1 && "brightness-[0.62]",
          // A draft is not real yet: a dashed line runs inside its edge.
          draft &&
            "after:pointer-events-none after:absolute after:inset-[7px] after:rounded-[20px] after:border-[1.2px] after:border-dashed after:border-[rgb(200_210_255/0.42)]",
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
