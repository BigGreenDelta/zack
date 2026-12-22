import { useSyncExternalStore } from "react";

/**
 * How the app looks on this device: like the device itself ("auto"), or
 * always dark or light. Kept in localStorage, and applied as `data-look` on
 * <html> before first paint (`lookScript`), so the page never flashes.
 */
export type Look = "auto" | "dark" | "light";

export const looks = ["auto", "light", "dark"] as const satisfies Look[];

const KEY = "zack.look";
const listeners = new Set<() => void>();
const LIGHT = "(prefers-color-scheme: light)";

/** The browser chrome around the app follows the ground colour. */
const themeColors = { dark: "#0c0d10", light: "#dfe3e9" };

/** Anything unknown, also the old "glut", follows the device. */
export const parseLook = (raw: string | null): Look =>
  raw === "dark" || raw === "light" ? raw : "auto";

// Runs in <head> before the body paints; keep it in step with `applyLook`.
export const lookScript = `(function(){var l;try{l=localStorage.getItem("${KEY}")}catch(e){}if(l!=="dark"&&l!=="light")l=matchMedia("${LIGHT}").matches?"light":"dark";document.documentElement.dataset.look=l;var m=document.querySelector('meta[name="theme-color"]');if(m)m.content=l==="dark"?"${themeColors.dark}":"${themeColors.light}"})()`;

/** The look on screen: what was chosen, or what the device asks for. */
const shownLook = (look: Look): ShownLook =>
  look !== "auto" ? look : window.matchMedia(LIGHT).matches ? "light" : "dark";

function applyLook(look: Look) {
  const shown = shownLook(look);
  document.documentElement.dataset.look = shown;
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute("content", themeColors[shown]);
}

function read(): Look {
  if (typeof document === "undefined") return "auto";
  try {
    return parseLook(localStorage.getItem(KEY));
  } catch {
    return "auto";
  }
}

export function setLook(look: Look) {
  applyLook(look);
  try {
    if (look === "auto") localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, look);
  } catch {
    // Storage unavailable: the look holds until the tab closes.
  }
  for (const listener of listeners) listener();
}

/** To light or dark; what the device already shows needs no choice of its own. */
export const switchLook = (shown: ShownLook) =>
  setLook(shownLook("auto") === shown ? "auto" : shown);

function subscribe(listener: () => void) {
  listeners.add(listener);
  // Another tab changed the look: follow it.
  const onStorage = (event: StorageEvent) => {
    if (event.key !== KEY && event.key !== null) return;
    applyLook(parseLook(event.newValue));
    listener();
  };
  // The device switched between day and night.
  const device = window.matchMedia(LIGHT);
  const onDevice = () => {
    if (read() === "auto") applyLook("auto");
    listener();
  };
  window.addEventListener("storage", onStorage);
  device.addEventListener("change", onDevice);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", onStorage);
    device.removeEventListener("change", onDevice);
  };
}

export type ShownLook = "dark" | "light";

/** The person's choice for this device. */
export function useLook() {
  return useSyncExternalStore(subscribe, read, () => "auto" as Look);
}

/** What is on screen now: dark or light, whoever chose it. */
export function useShownLook() {
  return useSyncExternalStore(
    subscribe,
    () => shownLook(read()),
    () => "dark" as const,
  );
}
