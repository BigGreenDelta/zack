import { animate, type MotionValue } from "motion/react";
import { type MouseEvent, type PointerEvent, useRef } from "react";
import { useDragEscape } from "../ui/useDragEscape";

export type Swipe = "right" | "left";
export type Velocity = { x: number; y: number };

export const COMMIT_X = 120;
export const snapBack = { type: "spring", duration: 0.4, bounce: 0.2 } as const;

/**
 * Where a release is heading: the offset plus the distance its velocity
 * still carries (px/s, decaying at 0.99 per ms as a fling on a phone does).
 * A card pulled far and flicked back toward the middle stays; a short fast
 * flick goes.
 */
export const projected = (offset: number, velocity: number) =>
  offset + ((velocity / 1000) * 0.99) / (1 - 0.99);

/** A side that does nothing gives way less and less, like a rubber band. */
const RUBBER = 0.55;
const rubber = (offset: number, span = COMMIT_X) =>
  Math.sign(offset) * (1 - 1 / ((Math.abs(offset) * RUBBER) / span + 1)) * span;

export function useInboxSwipe({
  x,
  y,
  grab,
  reduced,
  enabled,
  onSwipe,
  onTap,
}: {
  x: MotionValue<number>;
  y?: MotionValue<number>;
  /** 1 when the card was taken by its upper half, -1 by its lower: it tilts as held. */
  grab?: MotionValue<number>;
  reduced: boolean;
  enabled: (dir: Swipe) => boolean;
  onSwipe: (dir: Swipe, velocity: Velocity) => boolean;
  onTap?: () => void;
}) {
  const drag = useRef<{
    id: number;
    sx: number;
    sy: number;
    moved: boolean;
    startX: number;
    startY: number;
    touch: boolean;
    /** Past the commit line: crossing it again is felt once on a phone. */
    armed: boolean;
  } | null>(null);
  const suppressClick = useRef(false);
  const springHome = (velocity?: Velocity) => {
    drag.current = null;
    if (reduced) {
      x.jump(0);
      y?.jump(0);
      return;
    }
    animate(x, 0, { ...snapBack, velocity: velocity?.x });
    if (y) animate(y, 0, { ...snapBack, velocity: velocity?.y });
  };
  const watchEscape = useDragEscape(springHome);

  return {
    onPointerDown(event: PointerEvent) {
      if (event.button !== 0 || !event.isPrimary || drag.current) return;
      suppressClick.current = false;
      // Rows wait for the axis lock before taking capture.
      if (onTap) event.currentTarget.setPointerCapture(event.pointerId);
      // Caught mid-flight: it stays where it is, under the finger.
      x.stop();
      y?.stop();
      if (grab) {
        const box = event.currentTarget.getBoundingClientRect();
        grab.set(event.clientY < box.top + box.height / 2 ? 1 : -1);
      }
      drag.current = {
        id: event.pointerId,
        sx: event.clientX,
        startX: x.get(),
        sy: event.clientY,
        startY: y?.get() ?? 0,
        moved: false,
        touch: event.pointerType === "touch",
        armed: Math.abs(x.get()) > COMMIT_X,
      };
      watchEscape(event);
    },
    onPointerMove(event: PointerEvent) {
      const state = drag.current;
      if (!state || state.id !== event.pointerId) return;
      const dx = event.clientX - state.sx;
      const dy = event.clientY - state.sy;
      const offset = state.startX + dx;
      if (!state.moved && Math.hypot(dx, dy) > 6) {
        if (!onTap) {
          suppressClick.current = true;
          if (Math.abs(dx) <= Math.abs(dy) * 1.25) {
            springHome();
            return;
          }
          event.currentTarget.setPointerCapture(event.pointerId);
        }
        state.moved = true;
      }
      if (!state.moved) return;
      const open = enabled(offset > 0 ? "right" : "left");
      x.set(open ? offset : rubber(offset));
      y?.set(state.startY + dy * 0.15);
      // One short tick where letting go would decide, as a switch clicks.
      const past = open && Math.abs(offset) > COMMIT_X;
      if (past !== state.armed) {
        state.armed = past;
        if (past && state.touch && !reduced) navigator.vibrate?.(8);
      }
    },
    onPointerUp(event: PointerEvent) {
      const state = drag.current;
      if (!state || state.id !== event.pointerId) return;
      drag.current = null;
      if (!state.moved) {
        // A tap can interrupt a spring. Never strand the card off centre.
        if (state.startX || state.startY) springHome();
        onTap?.();
        return;
      }
      const ox = x.get();
      const velocity = { x: x.getVelocity(), y: y?.getVelocity() ?? 0 };
      // Decided by where the release is heading, not only where it is.
      const to = projected(ox, velocity.x);
      const dir: Swipe = to > 0 ? "right" : "left";
      if (
        Math.sign(to) === Math.sign(ox) &&
        Math.abs(ox) > 24 &&
        Math.abs(to) > COMMIT_X &&
        enabled(dir) &&
        onSwipe(dir, velocity)
      )
        return;
      springHome(velocity);
    },
    onPointerCancel(event: PointerEvent) {
      if (drag.current?.id === event.pointerId) springHome();
    },
    onLostPointerCapture(event: PointerEvent) {
      if (drag.current?.id === event.pointerId) springHome();
    },
    onClickCapture(event: MouseEvent) {
      if (onTap || !event.detail || !suppressClick.current) return;
      suppressClick.current = false;
      event.stopPropagation();
    },
  };
}
