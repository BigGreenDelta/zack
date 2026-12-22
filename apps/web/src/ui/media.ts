import { useSyncExternalStore } from "react";

/** Subscribes to a media query. `false` on the server and before hydration. */
export function useMediaQuery(query: string) {
  return useSyncExternalStore(
    (onChange) => {
      const list = window.matchMedia(query);
      list.addEventListener("change", onChange);
      return () => list.removeEventListener("change", onChange);
    },
    () => window.matchMedia(query).matches,
    () => false,
  );
}

/** Phone layout: sheets rise from the bottom instead of sliding in from the side. */
export function usePhone() {
  return useMediaQuery("(max-width: 639px)");
}

/**
 * The frame's narrow layout (below Tailwind's `md`): the pile, the page and
 * the desks lie on top of each other instead of side by side.
 */
export function useNarrow() {
  return useMediaQuery("(width < 48rem)");
}
