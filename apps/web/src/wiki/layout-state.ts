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

const wideQuery = "(min-width: 1024px)";
/** True when the tree sits next to the page (≥ 1024 px). Assumed on the server. */
export function useWide() {
  return useSyncExternalStore(
    (notify) => {
      const query = window.matchMedia(wideQuery);
      query.addEventListener("change", notify);
      return () => query.removeEventListener("change", notify);
    },
    () => window.matchMedia(wideQuery).matches,
    () => true,
  );
}
