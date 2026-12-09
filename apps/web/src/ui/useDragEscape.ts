import { useCallback, useEffect, useRef } from "react";

type View = Pick<EventTarget, "addEventListener" | "removeEventListener">;
type Captor = {
  hasPointerCapture(pointerId: number): boolean;
  releasePointerCapture(pointerId: number): void;
};

/**
 * Escape during a pointer drag cancels it: the owner puts everything back,
 * nothing is saved, and this pointer's release clicks nothing. Escape does
 * nothing else meanwhile (it does not also close a panel). The watch ends on
 * release, on pointer cancel, when the window loses focus, or when the owner
 * stops it; it leaves no listener behind.
 */
export function watchDragEscape(
  view: View,
  target: Captor,
  pointerId: number,
  onCancel: () => void,
) {
  let cancelled = false;
  const listeners: [string, (event: Event) => void][] = [];
  const listen = (type: string, fn: (event: Event) => void) => {
    view.addEventListener(type, fn, true);
    listeners.push([type, fn]);
  };
  const stop = () => {
    for (const [type, fn] of listeners.splice(0))
      view.removeEventListener(type, fn, true);
  };
  listen("keydown", (event) => {
    if (cancelled || (event as KeyboardEvent).key !== "Escape") return;
    event.preventDefault();
    event.stopImmediatePropagation();
    cancelled = true;
    if (target.hasPointerCapture(pointerId))
      target.releasePointerCapture(pointerId);
    onCancel();
  });
  const release = (event: Event) => {
    if ((event as PointerEvent).pointerId !== pointerId) return;
    stop();
    // The click the browser sends with this release, in the same task.
    if (cancelled && event.type === "pointerup") {
      listen("click", (click) => {
        click.preventDefault();
        click.stopImmediatePropagation();
      });
      setTimeout(stop, 0);
    }
  };
  listen("pointerup", release);
  listen("pointercancel", release);
  listen("blur", (event) => {
    if (event.target === view) stop();
  });
  return stop;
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
