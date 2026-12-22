/**
 * The element the page scrolls in. On a wide screen that is `main`, the
 * glass pane; on a phone the pile and the page share one scroll area around
 * it (`#workspace`).
 */
export function pageScroller() {
  const main = document.getElementById("main");
  if (!main) return null;
  return /auto|scroll/.test(getComputedStyle(main).overflowY)
    ? main
    : (document.getElementById("workspace") ?? main);
}
