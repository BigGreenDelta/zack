/**
 * Puts the focus on `target` when the button that had it is gone. Waits for a
 * frame after the pause: the window takes the focus back in a frame of its
 * own, and that one may be late. Whoever has moved on in the meantime keeps
 * the focus: only the page itself or a frame around `target` gives it up.
 */
export function landFocus(target: () => HTMLElement | null, done: () => void) {
  let frame = 0;
  const timer = setTimeout(() => {
    frame = requestAnimationFrame(() => {
      const element = target();
      const at = document.activeElement;
      if (element && (!at || at === document.body || at.contains(element)))
        element.focus();
      done();
    });
  }, 100);
  return () => {
    clearTimeout(timer);
    cancelAnimationFrame(frame);
  };
}
