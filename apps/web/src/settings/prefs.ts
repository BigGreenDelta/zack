import { useSyncExternalStore } from "react";

/**
 * Per-device preferences without an op behind them. They live in
 * localStorage; when storage is unavailable (private mode, blocked) the
 * defaults apply and changes last until the tab closes.
 */
export type Prefs = {
  /** A soft tick when a task is completed. Off by default (DESIGN.md, Sound). */
  completeSound: boolean;
  /** Silences the tick of "Prompt kopieren". */
  muteCopyTick: boolean;
};

const KEY = "zack.prefs";
const defaults: Prefs = { completeSound: false, muteCopyTick: false };
const listeners = new Set<() => void>();
let current: Prefs | null = null;

function read(): Prefs {
  if (current) return current;
  try {
    const stored = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    current = {
      completeSound: stored?.completeSound === true,
      muteCopyTick: stored?.muteCopyTick === true,
    };
  } catch {
    current = defaults;
  }
  return current;
}

export function getPrefs() {
  return typeof window === "undefined" ? defaults : read();
}

export function setPref<K extends keyof Prefs>(key: K, value: Prefs[K]) {
  current = { ...read(), [key]: value };
  try {
    localStorage.setItem(KEY, JSON.stringify(current));
  } catch {
    // Storage unavailable: the choice holds for this tab only.
  }
  for (const listener of listeners) listener();
}

export function usePrefs() {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    read,
    () => defaults,
  );
}
