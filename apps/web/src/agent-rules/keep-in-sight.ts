/**
 * Scrolls to an element and stays there while the lists above it load and
 * push it down, until the person does something or after four seconds.
 */
export function keepInSight(id: string) {
  const element = document.getElementById(id);
  if (!element) return;
  const watch = new ResizeObserver(() => element.scrollIntoView());
  for (let node = element.parentElement; node; node = node.parentElement)
    watch.observe(node);
  const events = ["wheel", "touchstart", "pointerdown", "keydown"];
  const stop = () => {
    watch.disconnect();
    clearTimeout(timer);
    for (const name of events) window.removeEventListener(name, stop);
  };
  const timer = setTimeout(stop, 4_000);
  for (const name of events) window.addEventListener(name, stop);
  return stop;
}
