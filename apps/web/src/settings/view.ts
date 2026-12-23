import {
  accentTones,
  type Choices,
  choose,
  isDefault,
  parseChoices,
  shownSurface,
  type View,
  viewOf,
} from "@zack/core/view";
import {
  type CSSProperties,
  createContext,
  useContext,
  useEffect,
  useMemo,
  useSyncExternalStore,
} from "react";
import { flushSync } from "react-dom";
import { errorText } from "../lib/api";

/**
 * How Zack looks on this device (`packages/core/src/view.ts` has the rules).
 * The choices are kept in a cookie, so the server draws the right frame and
 * nothing jumps on the first paint; a copy in localStorage brings the cookie
 * back where a browser throws it away after a week.
 */
const COOKIE = "zack_view";
const COPY = "zack.view";
/** Until 0.10 only the look was kept, under this key. */
const OLD_LOOK = "zack.look";
const LIGHT = "(prefers-color-scheme: light)";

export type ShownLook = "dark" | "light";
/** Everything that applies now, and whether light or dark is on screen. */
export type Shown = View & {
  shown: ShownLook;
  /** Flat white or black is on screen, not glass. */
  plain: boolean;
  chosen: boolean;
};

/** The browser's own bars around the app follow the ground colour. */
const grounds = {
  glass: { dark: "#0c0d10", light: "#dfe3e9" },
  classic: { dark: "#04050b", light: "#e9eef9" },
  plain: { dark: "#000000", light: "#ffffff" },
};

export const viewCookie = COOKIE;

/**
 * Runs in <head> before the body paints: only the browser knows whether the
 * device is light or dark, and what it kept before there was a cookie.
 */
export const lookScript = `(function(){var r=document.documentElement,l=r.dataset.look0;if(!l){try{l=localStorage.getItem("${OLD_LOOK}")}catch(e){}}if(l!=="dark"&&l!=="light")l=matchMedia("${LIGHT}").matches?"light":"dark";r.dataset.look=l;if(!r.dataset.surface0)r.dataset.surface=r.dataset.design==="classic"&&l==="light"?"plain":"glass";var g=${JSON.stringify(grounds)}[r.dataset.surface==="plain"?"plain":r.dataset.design]||{},m=document.querySelector('meta[name="theme-color"]');if(m&&g[l])m.content=g[l]})()`;

const read = (storage: () => string | null | undefined) => {
  try {
    return storage() ?? null;
  } catch {
    // Storage may be blocked.
    return null;
  }
};

const cookie = () => {
  const found = new RegExp(`(?:^|;\\s*)${COOKIE}=([^;]*)`).exec(
    document.cookie,
  );
  return found ? decodeURIComponent(found[1]) : null;
};

/** What this browser kept. */
export function keptChoices(): Choices {
  const choices = parseChoices(
    read(cookie) ?? read(() => localStorage.getItem(COPY)),
  );
  if (choices.look) return choices;
  const look = read(() => localStorage.getItem(OLD_LOOK));
  return look === "dark" || look === "light" ? { ...choices, look } : choices;
}

function keep(choices: Choices) {
  const text = JSON.stringify(choices);
  const age = isDefault(choices) ? 0 : 31_536_000;
  try {
    // biome-ignore lint/suspicious/noDocumentCookie: a cookie the server reads
    document.cookie = `${COOKIE}=${encodeURIComponent(text)}; path=/; max-age=${age}; samesite=lax`;
    if (age) localStorage.setItem(COPY, text);
    else localStorage.removeItem(COPY);
    localStorage.removeItem(OLD_LOOK);
  } catch {
    // Not kept: it holds until the tab closes.
  }
}

let current: Choices | undefined;
const listeners = new Set<() => void>();
const now = () => {
  current ??= keptChoices();
  return current;
};
function show(next: Choices) {
  current = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  // Another tab changed it: this one follows.
  const onStorage = (event: StorageEvent) => {
    if (event.key !== COPY && event.key !== null) return;
    const next = parseChoices(event.newValue);
    void Promise.resolve(sheet(viewOf(next).design)).then(
      (there) => there && show(next),
    );
  };
  window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", onStorage);
  };
}

function onDevice(listener: () => void) {
  const device = window.matchMedia(LIGHT);
  device.addEventListener("change", listener);
  return () => device.removeEventListener("change", listener);
}

/** A sheet that failed to load is an object too, but one without rules. */
function usable({ sheet }: HTMLLinkElement) {
  try {
    return !!sheet?.cssRules.length;
  } catch {
    return false;
  }
}

/**
 * Whether the sheet of a design is there, once the browser knows; the other
 * one waits its turn. One that did not arrive is asked for again.
 */
function sheet(design: Shown["design"]): true | Promise<boolean> {
  const link = document.querySelector<HTMLLinkElement>(
    `link[data-sheet="${design}"]`,
  );
  if (!link || usable(link)) return true;
  return new Promise((ready) => {
    link.addEventListener("load", () => ready(true), { once: true });
    link.addEventListener("error", () => ready(false), { once: true });
    const [tried] = performance.getEntriesByName(link.href).slice(-1);
    // Failed, not on its way: a new address asks again, the same one does not.
    if (link.sheet || (tried as PerformanceResourceTiming)?.responseEnd) {
      const { href } = link;
      link.removeAttribute("href");
      link.setAttribute("href", href);
    }
  });
}

/** What was chosen last, also while its sheet is still on the way. */
let chosen: Choices | undefined;

/**
 * Shows a change at once. Another design fades over; the rest is instant, so
 * the next press is never lost under a fade.
 */
function present(next: Choices) {
  chosen = next;
  const { design } = viewOf(next);
  const change = () => {
    chosen = undefined;
    keep(next);
    if (
      viewOf(now()).design === design ||
      !document.startViewTransition ||
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    )
      return show(next);
    const fade = document.startViewTransition(() =>
      flushSync(() => show(next)),
    );
    // A second change cuts the first fade short; nobody waits for it.
    for (const step of [fade.ready, fade.finished, fade.updateCallbackDone])
      step.catch(() => undefined);
  };
  const there = sheet(design);
  if (there === true) return change();
  void there.then((arrived) => {
    // Something else was chosen meanwhile: that one shows itself.
    if (chosen !== next) return;
    if (arrived) return change();
    // Never a page without its sheet: the design on screen stays.
    chosen = undefined;
    void import("../ui/Toast").then(({ toast }) =>
      toast.error(errorText(new TypeError("Failed to fetch"))),
    );
  });
}

export const changeView = (change: Partial<View>) =>
  present(choose(chosen ?? now(), change));

/** Back to standard, everything at once. Returns the way back. */
export function resetView() {
  const before = now();
  present({});
  return () => present(before);
}

/** The root alone reads the store; everything below it reads the context. */
export function useRootView(initial: Choices): Shown {
  const choices = useSyncExternalStore(subscribe, now, () => initial);
  const device = useSyncExternalStore<ShownLook>(
    onDevice,
    () => (window.matchMedia(LIGHT).matches ? "light" : "dark"),
    () => "dark",
  );
  const view = useMemo((): Shown => {
    const view = viewOf(choices);
    const shown = view.look === "auto" ? device : view.look;
    return {
      ...view,
      shown,
      plain: shownSurface(view, shown) === "plain",
      chosen: !isDefault(choices),
    };
  }, [choices, device]);
  // Some browsers forget a script's cookie after a week: write it again.
  useEffect(() => {
    if (!isDefault(now())) keep(now());
  }, []);
  useEffect(() => {
    document
      .querySelector('meta[name="theme-color"]')
      ?.setAttribute(
        "content",
        grounds[view.plain ? "plain" : view.design][view.shown],
      );
  }, [view.design, view.plain, view.shown]);
  return view;
}

/** What <html> carries, for the sheets and for the script before the paint. */
export function viewAttributes(view: Shown) {
  const tone =
    view.accent === "standard" ? undefined : accentTones[view.accent];
  return {
    "data-design": view.design,
    "data-look": view.shown,
    // Only a choice; without one the script asks the device.
    "data-look0": view.look === "auto" ? undefined : view.look,
    "data-surface": view.plain ? "plain" : "glass",
    "data-surface0": view.surface === "auto" ? undefined : view.surface,
    "data-density": view.density,
    "data-accent": tone && view.accent,
    "data-slim": view.slim ? "" : undefined,
    "data-desks": view.desks ? "" : undefined,
    "data-pile": view.pile ? "" : undefined,
    style: tone
      ? ({
          "--accent-dark": tone.dark,
          "--accent-light": tone.light,
          "--accent-metal": tone.metal,
        } as CSSProperties)
      : undefined,
  };
}

export const ViewContext = createContext<Shown>({
  ...viewOf({}),
  shown: "dark",
  plain: false,
  chosen: false,
});
export const useView = () => useContext(ViewContext);
export const useClassic = () => useView().design === "classic";
