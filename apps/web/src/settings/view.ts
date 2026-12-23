import {
  accentTones,
  type Choices,
  choose,
  isDefault,
  parseChoices,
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
export type Shown = View & { shown: ShownLook; chosen: boolean };

/** The browser's own bars around the app follow the ground colour. */
const grounds = {
  glass: { dark: "#0c0d10", light: "#dfe3e9" },
  classic: { dark: "#04050b", light: "#ffffff" },
};

export const viewCookie = COOKIE;

/**
 * Runs in <head> before the body paints: only the browser knows whether the
 * device is light or dark, and what it kept before there was a cookie.
 */
export const lookScript = `(function(){var r=document.documentElement,l=r.dataset.look0;if(!l){try{l=localStorage.getItem("${OLD_LOOK}")}catch(e){}}if(l!=="dark"&&l!=="light")l=matchMedia("${LIGHT}").matches?"light":"dark";r.dataset.look=l;var g=${JSON.stringify(grounds)}[r.dataset.design]||{},m=document.querySelector('meta[name="theme-color"]');if(m&&g[l])m.content=g[l]})()`;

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
    void Promise.resolve(sheet(viewOf(next).design)).then(() => show(next));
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

/** The sheet of a design, once the browser has it; the other one waits its turn. */
function sheet(design: Shown["design"]) {
  const link = document.querySelector<HTMLLinkElement>(
    `link[data-sheet="${design}"]`,
  );
  if (!link || link.sheet) return undefined;
  return new Promise<void>((ready) => {
    link.addEventListener("load", () => ready(), { once: true });
    link.addEventListener("error", () => ready(), { once: true });
  });
}

/**
 * Shows a change at once. A change of the whole picture fades over; the rest
 * is instant, so a switch answers under the finger.
 */
function present(next: Choices) {
  const before = viewOf(now());
  const after = viewOf(next);
  keep(next);
  const picture =
    before.design !== after.design ||
    before.look !== after.look ||
    before.accent !== after.accent;
  const change = () => {
    if (
      !picture ||
      !document.startViewTransition ||
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    )
      return show(next);
    document.startViewTransition(() => flushSync(() => show(next)));
  };
  // Never without a sheet: on a slow line the old picture stays that long.
  const loading = sheet(after.design);
  if (loading) void loading.then(change);
  else change();
}

export const changeView = (change: Partial<View>) =>
  present(choose(now(), change));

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
    return {
      ...view,
      shown: view.look === "auto" ? device : view.look,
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
      ?.setAttribute("content", grounds[view.design][view.shown]);
  }, [view.design, view.shown]);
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
    "data-density": view.density,
    "data-accent": tone && view.accent,
    "data-slim": view.slim ? "" : undefined,
    "data-desks": view.desks ? "" : undefined,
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
  chosen: false,
});
export const useView = () => useContext(ViewContext);
export const useClassic = () => useView().design === "classic";
