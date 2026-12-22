/** A task whose panel should open on the blocker form (from the palette). */
let requested: number | null = null;
const listeners = new Set<() => void>();

export function requestBlocker(num: number) {
  requested = num;
  for (const listener of listeners) listener();
}

/** True once for the task that was asked for. */
export function takeBlockerRequest(num: number) {
  if (requested !== num) return false;
  requested = null;
  return true;
}

export function onBlockerRequest(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
