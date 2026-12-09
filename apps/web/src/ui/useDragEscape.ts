import { useCallback, useEffect, useRef } from "react";

type View = Pick<EventTarget, "addEventListener" | "removeEventListener">;
type Captor = {
  hasPointerCapture(pointerId: number): boolean;
  releasePointerCapture(pointerId: number): void;
};

/**
 * Escape during a pointer drag cancels it: the owner puts everything back,
 * nothing is saved, and the release that follows clicks nothing. Escape does
 * nothing else meanwhile (it does not also close a panel). The watch ends on
 * release, on pointer cancel, on Escape, or when the owner stops it.
 */
export function watchDragEscape(
  view: View,
  target: Captor,
  pointerId: number,
  onCancel: () => void,
) {
  const stop = () => {
    view.removeEventListener("keydown", onKey, true);
    view.removeEventListener("pointerup", onEnd, true);
    view.removeEventListener("pointercancel", onEnd, true);
  };
  const onEnd = (event: Event) => {
    if ((event as PointerEvent).pointerId === pointerId) stop();
  };
  const onKey = (event: Event) => {
    if ((event as KeyboardEvent).key !== "Escape") return;
    event.preventDefault();
    event.stopImmediatePropagation();
    stop();
    if (target.hasPointerCapture(pointerId))
      target.releasePointerCapture(pointerId);
    swallowReleaseClick(view, pointerId);
    onCancel();
  };
  view.addEventListener("keydown", onKey, true);
  view.addEventListener("pointerup", onEnd, true);
  view.addEventListener("pointercancel", onEnd, true);
  return stop;
}

/** The click the browser sends right after this pointer's release. */
function swallowReleaseClick(view: View, pointerId: number) {
  const onClick = (event: Event) => {
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  const onUp = (event: Event) => {
    if ((event as PointerEvent).pointerId !== pointerId) return;
    view.removeEventListener("pointerup", onUp, true);
    view.removeEventListener("pointercancel", onUp, true);
    // The click comes in the same task as the release.
    setTimeout(() => view.removeEventListener("click", onClick, true), 0);
  };
  view.addEventListener("click", onClick, true);
  view.addEventListener("pointerup", onUp, true);
  view.addEventListener("pointercancel", onUp, true);
}

/**
 * For hand-built pointer drags. Call the returned function on pointer down,
 * after the drag has started; `onCancel` is the component's own reset.
 */
export function useDragEscape(onCancel: () => void) {
  const cancel = useRef(onCancel);
  cancel.current = onCancel;
  const stop = useRef<(() => void) | null>(null);
  useEffect(() => () => stop.current?.(), []);
  return useCallback((event: { currentTarget: Element; pointerId: number }) => {
    stop.current?.();
    stop.current = watchDragEscape(
      window,
      event.currentTarget,
      event.pointerId,
      () => cancel.current(),
    );
  }, []);
}
