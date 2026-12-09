import { useSyncExternalStore } from "react";

/**
 * Per-device preferences without an op behind them. They live in
 * localStorage; when storage is unavailable (private mode, blocked) the
 * defaults apply and changes last until the tab closes.
 */
export type Prefs = {
  /** Quiet UI sounds on this device. On by default. */
  sounds: boolean;
};

const KEY = "zack.prefs";
const defaults: Prefs = { sounds: true };
const listeners = new Set<() => void>();
let current: Prefs | null = null;

/**
 * Parses stored preferences, honouring an explicit opt-out from the older
 * two-switch schema (`muteCopyTick: true` with `completeSound` not turned on).
 */
export function parseStoredPrefs(raw: string | null): Prefs {
  if (!raw) return defaults;
  try {
    const stored = JSON.parse(raw) as Record<string, unknown> | null;
    if (!stored || typeof stored !== "object") return defaults;
    if (typeof stored.sounds === "boolean") {
      return { sounds: stored.sounds };
    }
    if (stored.muteCopyTick === true && stored.completeSound !== true) {
      return { sounds: false };
    }
    return defaults;
  } catch {
    return defaults;
  }
}

function read(): Prefs {
  if (current) return current;
  try {
    current = parseStoredPrefs(localStorage.getItem(KEY));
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

export function subscribePrefs(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Clears the in-memory cache so tests can re-read from storage. */
export function resetPrefsCache() {
  current = null;
}

export function usePrefs() {
  return useSyncExternalStore(subscribePrefs, read, () => defaults);
}
