import { useSyncExternalStore } from "react";

/** Asks the mounted document tree to show its inline "new document" row. */
const listeners = new Set<() => void>();
export function requestNewDoc() {
  for (const listener of listeners) listener();
}
export function onNewDocRequest(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * The tree sits in the free space right of the page column only when there
 * is room for both: 240 px rail, 824 px column centred, 264 px tree.
 */
const wideQuery = "(min-width: 1600px)";
/** True when the tree sits next to the page (≥ 1600 px). The server assumes not: most screens are narrower, so first paint matches. */
export function useWide() {
  return useSyncExternalStore(
    (notify) => {
      const query = window.matchMedia(wideQuery);
      query.addEventListener("change", notify);
      return () => query.removeEventListener("change", notify);
    },
    () => window.matchMedia(wideQuery).matches,
    () => false,
  );
}
