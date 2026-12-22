import { useSyncExternalStore } from "react";

/**
 * How the rest of the frame talks to the pile without owning it: bring a card
 * up, press its release, know which one lies on top.
 */

/** A store of one value; the server and the first paint see nothing. */
function store<T>() {
  let value: T | null = null;
  const listeners = new Set<() => void>();
  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };
  return {
    set(next: T | null) {
      if (next === value) return;
      value = next;
      for (const listener of listeners) listener();
    },
    get: () => value,
    use: () =>
      useSyncExternalStore(
        subscribe,
        () => value,
        () => null,
      ),
  };
}

type Wanted = { request: string };
const wanted = store<Wanted>();
const top = store<string>();

/**
 * Puts the card of this request on top of the pile: its task, its desk or its
 * visitor was pressed. A pile that comes on screen later still does it.
 */
export const bringUp = (request: string) => wanted.set({ request });
export const useWanted = wanted.use;
/** The pile has it: the next press on the same task counts again. */
export const settleWanted = (done: Wanted) => {
  if (wanted.get() === done) wanted.set(null);
};

/** The request whose card lies on top, if it is one. */
export const publishTop = top.set;
export const useTopRequest = top.use;

type Listener = (request: string) => boolean;
const listeners = new Set<Listener>();

/**
 * The parcel in the team room is the same button as the one on its card: the
 * pile takes the card's own affirmative option, so there is one path with the
 * same operation and the same guards. False when no pile on screen holds this
 * request: bring up its card instead.
 */
export const release = (request: string) =>
  [...listeners].some((listener) => listener(request));

export function onRelease(listener: Listener) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
