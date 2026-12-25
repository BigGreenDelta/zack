/** What to point out for a text on the screen: its row, its field, its section. */
function targetOf(pane: HTMLElement, title: string) {
  for (const element of pane.querySelectorAll<HTMLElement>(
    "label, h3, span, button, a, legend",
  )) {
    if (element.textContent?.trim() !== title && element.title !== title)
      continue;
    if (element instanceof HTMLLabelElement && element.htmlFor)
      return element.parentElement;
    const row = element.closest<HTMLElement>("label, button, a, section");
    return row && pane.contains(row) ? row : element.parentElement;
  }
  return null;
}

/**
 * Scrolls to a setting, puts the focus there and marks it for a moment. What
 * is still loading gets two seconds to appear.
 */
export function pointOut(pane: HTMLElement, title: string) {
  let marked: HTMLElement | null = null;
  let timer: ReturnType<typeof setTimeout>;
  const clear = () => {
    marked?.removeAttribute("data-marked");
    marked = null;
  };
  const look = () => {
    const target = targetOf(pane, title);
    if (!target) return false;
    watch.disconnect();
    clearTimeout(timer);
    marked = target;
    target.setAttribute("data-marked", "");
    target.scrollIntoView({ block: "center" });
    // Not into a field: a phone would raise its keyboard.
    if (!target.matches("button, a")) target.tabIndex = -1;
    target.focus({ preventScroll: true });
    timer = setTimeout(clear, 2600);
    return true;
  };
  const watch = new MutationObserver(look);
  timer = setTimeout(() => watch.disconnect(), 2000);
  if (!look()) watch.observe(pane, { childList: true, subtree: true });
  return () => {
    watch.disconnect();
    clearTimeout(timer);
    clear();
  };
}
