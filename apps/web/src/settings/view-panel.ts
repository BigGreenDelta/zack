import { useSyncExternalStore } from "react";

/** Whether "Ansicht anpassen" is open. It outlives the frame around it. */
let open = false;
const listeners = new Set<() => void>();
const set = (next: boolean) => {
  if (next === open) return;
  open = next;
  for (const listener of listeners) listener();
};

export const openViewPanel = () => set(true);
export const closeViewPanel = () => set(false);
export const toggleViewPanel = () => set(!open);
export const useViewPanel = () =>
  useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    () => open,
    () => false,
  );
